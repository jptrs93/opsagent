package state

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"reflect"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func TestARejectedOperationWritesNothingAndAWriteIsPublishedAsItWasBuilt(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	ctx := context.Background()
	before := erru.Must(s.q.LastBlockSeq(ctx))
	sub, unsub := subscribePublished(s)
	defer unsub()
	stop := errors.New("rejected")
	author := apigen.UserAuthor(1)
	var built []apigen.Applied
	var builtSeq int64
	var builtAt time.Time
	reject := true
	write := func(q *pq.Queries, b *Block) error {
		if reject {
			return stop
		}
		id, err := q.NextDeploymentID(ctx)
		if err != nil {
			return err
		}
		def := &apigen.Deployment{ID: id, Name: "written", SpaceID: defaultSpaceID, Spec: *nonEmptySpec(), Scheduling: apigen.DedicatedScheduling(true, 1)}
		builtSeq, builtAt = b.Seq(), b.Now()
		built = b.Apply(ctx, pq.DeploymentMutation(pq.Create, def))
		return nil
	}
	err := Write(s, author, write)
	reject = false
	if !errors.Is(err, stop) || erru.Must(s.q.LastBlockSeq(ctx)) != before {
		t.Fatalf("rejection = %v", err)
	}
	select {
	case <-sub:
		t.Fatal("a rejection published")
	default:
	}
	if err := Write(s, author, write); err != nil {
		t.Fatal(err)
	}
	got := <-sub
	if got.BlockSeq != before+1 || got.BlockSeq != builtSeq || got.Reported.Present || len(got.Core.Value.Events) != 1 || len(got.Core.Value.Events[0].Mutations) != 1 || len(built) != 1 {
		t.Fatalf("incorrect writer block: %+v", got.Block)
	}
	event := &got.Core.Value.Events[0]
	m := &event.Mutations[0]
	if m.Type() != apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT || m.Kind() != apigen.MutationKind_MUTATION_KIND_CREATE || m.EntityID() != built[0].Mutation.EntityID() || m.Header.Version != 1 {
		t.Fatalf("writer mutation: %+v", m)
	}
	if !reflect.DeepEqual(event.Header, author.Header(builtAt.UnixMilli())) || !reflect.DeepEqual(*m, built[0].Mutation) {
		t.Fatal("store changed what the writer built")
	}
	if md := built[0].Metadata; md.BlockSeq() != got.BlockSeq || md.Authorship.Version != 1 || !reflect.DeepEqual(md, got.rows[entityKey{m.Type(), m.EntityID()}]) {
		t.Fatalf("the metadata the write returned differs from the row: %+v", md)
	}
	assertBlockMatchesLog(t, s, got)
}

func TestGrantEventsMatchRowsAndBootstrapReplay(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	ctx := context.Background()
	replay := fullFold(t, s.q)
	sub, unsub := subscribePublished(s)
	defer unsub()
	check := func(kind apigen.AuthzVerb, id uint64) *apigen.AuthzGrant {
		t.Helper()
		block := <-sub
		assertBlockMatchesLog(t, s, block)
		mutations := mutationsOfBlock(block.Block)
		if len(mutations) != 1 {
			t.Fatalf("grant writer published %d mutations", len(mutations))
		}
		m := mutations[0]
		if m.Type() != apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT || m.EntityID() != id || m.Verb() != kind {
			t.Fatalf("invalid grant mutation: %+v", m)
		}
		foldInto(replay, block.Block)
		assertFoldEqual(t, "grant replay", snapshotFold(t, s.q), replay)
		assertSnapshotMatchesRebuild(t, s.q)
		if entity := m.Entity(); entity != nil {
			header := &block.Core.Value.Events[0].Header
			if md := block.rows[entityKey{m.Type(), id}]; md.CreatedTime != block.Time || !reflect.DeepEqual(md.Authorship.AuthorOf(), header.AuthorOf()) {
				t.Fatalf("grant metadata %+v differs from the header of its event %+v", md, header)
			}
			return entity.Value.AuthzGrant
		}
		return nil
	}
	first := insertGrantForTest(t, s, 7, apigen.UserAuthor(3), 123)
	created := check(apigen.AuthzVerb_AUTHZ_VERB_CREATE, first)
	if created == nil || !slices.Equal(created.Users.ExactUsers.Value.Values, []uint64{7}) || created.Grant.Value.Template == nil || created.Grant.Value.Template.TemplateID != 2 {
		t.Fatalf("grant payload lost its facts: %+v", created)
	}
	second := insertGrantForTest(t, s, 8, s.Self(), 124)
	check(apigen.AuthzVerb_AUTHZ_VERB_CREATE, second)
	createdRow := erru.Must(s.q.GetAuthzGrant(ctx, first))
	if createdRow.TemplateID != 2 {
		t.Fatalf("grant row template = %d, want the template the grant names", createdRow.TemplateID)
	}
	if value := erru.Must(pq.AuthzGrantEntity(createdRow)); !reflect.DeepEqual(&value, created) {
		t.Fatalf("grant row %+v differs from the published payload %+v", value, created)
	}
	deleteGrantForTest(t, s, first)
	check(apigen.AuthzVerb_AUTHZ_VERB_DELETE, first)
	if _, err := s.q.GetAuthzGrant(ctx, first); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("deleted grant still has a row: %v", err)
	}
	if latest := erru.Must(s.q.LatestMutation(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, first)); latest.Kind() != apigen.MutationKind_MUTATION_KIND_DELETE {
		t.Fatalf("newest logged grant mutation = %v, want a delete", latest.Kind())
	}
	grants := replay[apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT]
	if len(grants) != 1+len(authz.BuiltinGrants()) || grants[second] == nil {
		t.Fatal("grant deletion removed an unrelated grant")
	}
	history := erru.Must(s.q.Blocks(ctx, createdRow.Meta.BlockSeq()-1, createdRow.Meta.BlockSeq()))
	if len(history) != 1 {
		t.Fatalf("grant creation history was lost: %+v", history)
	}
	if logged := mutationsOfBlock(history[0]); len(logged) != 1 || logged[0].Type() != apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT || logged[0].EntityID() != first {
		t.Fatalf("grant creation history was lost: %+v", logged)
	}
}

func insertGrantForTest(t *testing.T, s *Engine, userID uint64, author apigen.Author, createdAt int64) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := writeAtForTest(s, createdAt, author, func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		if err != nil {
			return err
		}
		value := apigen.AuthzGrant{Users: apigen.AuthzUserSelector{ExactUsers: apigen.Some(apigen.UserIdList{Values: []uint64{userID}})}, Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: 2}}}}
		b.Apply(ctx, pq.AuthzGrantMutation(pq.Create, id, value))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return id
}

func deleteGrantForTest(t *testing.T, s *Engine, id uint64) {
	t.Helper()
	ctx := context.Background()
	if err := writeAtForTest(s, 456, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetAuthzGrant(ctx, id); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, id))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}
