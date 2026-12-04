package webuihandler

import (
	"context"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type clonedValues struct {
	secretSource, plainValueSource uint64
	secret, plainValue             pq.Mutation
	blockSeq                       int64
}

func cloneValuesForTest(t *testing.T, h *Handler, to, secret, plainValue uint64) clonedValues {
	t.Helper()
	ctx := context.Background()
	out := clonedValues{secretSource: secret, plainValueSource: plainValue}
	if err := state.Write(h.Store, apigen.UserAuthor(1), func(q *pq.Queries, b *state.Block) error {
		secretRow, err := q.GetSecretRowByID(ctx, secret)
		if err != nil {
			return err
		}
		secretVersion, err := q.GetSecretVersion(ctx, apigen.ValueRef{ID: secretRow.ID, Version: secretRow.ValueVersion})
		if err != nil {
			return err
		}
		plainRow, err := q.GetPlainValueRowByID(ctx, plainValue)
		if err != nil {
			return err
		}
		plainVersion, err := q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: plainRow.ID, Version: plainRow.ValueVersion})
		if err != nil {
			return err
		}
		secretID, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET)
		if err != nil {
			return err
		}
		plainID, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
		if err != nil {
			return err
		}
		sealed, value := pq.SecretEntity(secretRow, secretVersion), pq.PlainValueEntity(plainRow, plainVersion)
		sealed.SpaceID, value.SpaceID = to, to
		out.secret = pq.CloneMutation(pq.SecretMutation(pq.Create, secretID, sealed), secret)
		out.plainValue = pq.CloneMutation(pq.PlainValueMutation(pq.Create, plainID, value), plainValue)
		out.blockSeq = b.Seq()
		b.Apply(ctx, out.secret, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SECRET, secret),
			out.plainValue, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, plainValue))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return out
}

// assertCloneLeaves checks a frame states a cloned value as a new object at
// version 1 written by the commit, with no sealed bytes.
func assertCloneLeaves(t *testing.T, label string, frame *apigen.BlockFrame, want pq.Mutation, blockSeq int64) {
	t.Helper()
	leaf := writtenLeaf(frame, want.Type)
	if leaf == nil || leaf.place.EntityID != want.ID {
		t.Fatalf("%s: a browser received %+v, want the leaves of %v %d", label, frame, want.Type, want.ID)
	}
	if leaf.place.Version != 1 || leaf.meta.Authorship.Version != 1 || leaf.meta.CreatedTime == 0 || leaf.meta.BlockSeq() != blockSeq {
		t.Fatalf("%s: %v %d carries metadata %+v at version %d", label, want.Type, want.ID, leaf.meta, leaf.place.Version)
	}
	if s := leaf.entity.Value.Secret; s != nil && s.Sealed.Present {
		t.Fatalf("%s: a cloned secret reached a browser with its sealed value", label)
	}
}

func TestABrowserReceivesACloneAsANewObjectWithoutItsSource(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	secret, err := h.Secrets.Create("token", []byte("s"), apigen.UserAuthor(1), staging.ID, 0)
	if err != nil {
		t.Fatal(err)
	}
	plainValue, err := values.CreatePlainValue(h.Store, "level", staging.ID, 0, apigen.UserAuthor(1), "one")
	if err != nil {
		t.Fatal(err)
	}
	admin, scoped := followUser(t, h, 1), followUser(t, h, 2)
	const secretKind, plainKind = apigen.CoreEntityType_CORE_ENTITY_SECRET, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	names := func(frame *apigen.BlockFrame, ids ...uint64) bool {
		named := false
		sentOf(frame).Each(func(tree apigen.StateTree, c *apigen.StateChange) {
			place := apigen.PlaceOf(tree, c.Path)
			named = named || slices.Contains(ids, place.EntityID) && (place.EntityType == secretKind || place.EntityType == plainKind)
		})
		return named
	}

	in := cloneValuesForTest(t, h, nodes.DefaultSpaceID, secret.SecretID, plainValue.PlainValueID)
	msgs := scoped.drain()
	if len(msgs) != 1 || sentOf(frameOf(msgs[0])).Len() != 4 {
		t.Fatalf("a viewer of the destination alone received %+v, want the id leaf and the version of each clone", msgs)
	}
	assertCloneLeaves(t, "stream", frameOf(msgs[0]), in.secret, in.blockSeq)
	assertCloneLeaves(t, "stream", frameOf(msgs[0]), in.plainValue, in.blockSeq)
	if names(frameOf(msgs[0]), in.secretSource, in.plainValueSource) {
		t.Fatalf("a viewer of the destination alone received a change of a source: %+v", msgs[0])
	}
	msgs = admin.drain()
	if len(msgs) != 1 || sentOf(frameOf(msgs[0])).Len() != 8 {
		t.Fatalf("a viewer of both spaces received %+v, want the clones, two removals and the counts of the two types", msgs)
	}
	assertCloneLeaves(t, "stream", frameOf(msgs[0]), in.secret, in.blockSeq)
	assertCloneLeaves(t, "stream", frameOf(msgs[0]), in.plainValue, in.blockSeq)
	if !slices.Equal(admin.lost(secretKind), []uint64{in.secretSource}) || !slices.Equal(admin.lost(plainKind), []uint64{in.plainValueSource}) {
		t.Fatalf("a viewer of both spaces did not receive the removal of each source: %s", frameText(msgs[0]))
	}
	admin.assertCurrent("after the clone")
	scoped.assertCurrent("after the clone")

	for label, receipt := range map[string]func(apigen.Context, apigen.CoreEntityType, uint64) *apigen.BlockFrame{"receipt": h.written, "writer receipt": h.writtenToWriter} {
		for _, user := range []uint64{1, 2} {
			for _, want := range []pq.Mutation{in.secret, in.plainValue} {
				u := receipt(enforceCtx(user, false), want.Type, want.ID)
				if u.BlockSeq != in.blockSeq || sentOf(u).Len() != 3 || !u.Core.Value.Changes[0].Removed {
					t.Fatalf("%s for user %d = %+v", label, user, u)
				}
				assertCloneLeaves(t, label, u, want, in.blockSeq)
			}
		}
	}
	if u := h.written(enforceCtx(3, false), in.secret.Type, in.secret.ID); sentOf(u).Len() != 0 {
		t.Fatalf("a caller who may not see the clone received %+v", u)
	}

	out := cloneValuesForTest(t, h, staging.ID, in.secret.ID, in.plainValue.ID)
	msgs = scoped.drain()
	if len(msgs) != 1 || sentOf(frameOf(msgs[0])).Len() != 2 {
		t.Fatalf("a viewer of the source alone received %+v, want the two removals", msgs)
	}
	if !slices.Equal(scoped.lost(secretKind), []uint64{in.secret.ID}) || !slices.Equal(scoped.lost(plainKind), []uint64{in.plainValue.ID}) {
		t.Fatalf("a viewer of the source alone did not receive the removal of each: %+v", msgs[0])
	}
	if u := h.written(enforceCtx(2, false), out.secret.Type, out.secret.ID); sentOf(u).Len() != 0 {
		t.Fatalf("a caller who may not see the destination received %+v", u)
	}
	scoped.assertCurrent("after the clone back")
}
