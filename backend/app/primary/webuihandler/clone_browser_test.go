package webuihandler

import (
	"context"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type clonedValues struct {
	secretSource, plainValueSource uint64
	secret, plainValue             pq.Mutation
}

func cloneValuesForTest(t *testing.T, h *Handler, to, secret, plainValue uint64) clonedValues {
	t.Helper()
	ctx := context.Background()
	out := clonedValues{secretSource: secret, plainValueSource: plainValue}
	if err := h.Store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: 1, EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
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
		out.secret = pq.CloneMutation(pq.SecretMutation(meta, secretID, sealed), secret)
		out.plainValue = pq.CloneMutation(pq.PlainValueMutation(meta, plainID, value), plainValue)
		return q.Apply(ctx, u, out.secret, pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_SECRET, secret),
			out.plainValue, pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, plainValue))
	}); err != nil {
		t.Fatal(err)
	}
	return out
}

func assertBrowserCreate(t *testing.T, label string, m *apigen.CoreMutation, want pq.Mutation) {
	t.Helper()
	if m.Value.Create == nil || m.Value.Clone != nil || m.Type() != want.Type || m.EntityID() != want.ID {
		t.Fatalf("%s: a browser received %+v, want a create of %v %d", label, m, want.Type, want.ID)
	}
	if source, ok := m.SourceID(); ok {
		t.Fatalf("%s: a browser received the source %d of %v %d", label, source, want.Type, want.ID)
	}
	if meta := m.Meta(); meta == nil || meta.ValueVersion != 1 || meta.CreatedTime == 0 || meta.UpdatedSeq != want.GlobalSeq {
		t.Fatalf("%s: %v %d carries meta %+v", label, want.Type, want.ID, meta)
	}
	if s := m.Entity().Value.Secret; s != nil && s.Sealed.Present {
		t.Fatalf("%s: a cloned secret reached a browser with its sealed value", label)
	}
	decoded, err := apigen.DecodeCoreMutation(m.Encode())
	if err != nil {
		t.Fatal(err)
	}
	if decoded.Value.Create == nil || decoded.Value.Clone != nil {
		t.Fatalf("%s: the bytes a browser receives decode as %+v", label, decoded)
	}
}

func TestABrowserReceivesACloneAsACreateWithoutItsSource(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	secret, err := h.Secrets.Create("token", []byte("s"), 1, staging.ID, 0)
	if err != nil {
		t.Fatal(err)
	}
	plainValue, err := values.CreatePlainValue(h.Store, "level", staging.ID, 0, 1, "one")
	if err != nil {
		t.Fatal(err)
	}
	admin, scoped := startTestEventStream(t, h, 1), startTestEventStream(t, h, 2)

	in := cloneValuesForTest(t, h, nodes.DefaultSpaceID, secret.SecretID, plainValue.PlainValueID)
	msg := recvMsg(t, scoped)
	if msg.Snapshot.Present || len(msg.Events) != 1 || len(msg.Events[0].Mutations) != 2 {
		t.Fatalf("a viewer of the destination alone received %+v, want the two creates", msg)
	}
	assertBrowserCreate(t, "stream", &msg.Events[0].Mutations[0], in.secret)
	assertBrowserCreate(t, "stream", &msg.Events[0].Mutations[1], in.plainValue)
	for i := range msg.Events[0].Mutations {
		if id := msg.Events[0].Mutations[i].EntityID(); id == in.secretSource || id == in.plainValueSource {
			t.Fatalf("a viewer of the destination alone received a mutation of the source %d", id)
		}
	}
	msg = recvMsg(t, admin)
	if msg.Snapshot.Present || len(msg.Events) != 1 || len(msg.Events[0].Mutations) != 4 {
		t.Fatalf("a viewer of both spaces received %+v, want two creates and two deletes", msg)
	}
	assertBrowserCreate(t, "stream", &msg.Events[0].Mutations[0], in.secret)
	assertBrowserCreate(t, "stream", &msg.Events[0].Mutations[2], in.plainValue)
	for i, source := range map[int]uint64{1: in.secretSource, 3: in.plainValueSource} {
		if m := &msg.Events[0].Mutations[i]; m.Value.Delete == nil || m.EntityID() != source {
			t.Fatalf("a viewer of both spaces received %+v, want the delete of %d", m, source)
		}
	}

	for label, receipt := range map[string]func(apigen.Context, pq.Mutation) *apigen.CoreWriteUpdate{"receipt": h.written, "writer receipt": h.writtenToWriter} {
		for _, user := range []uint64{1, 2} {
			for _, want := range []pq.Mutation{in.secret, in.plainValue} {
				u := receipt(enforceCtx(user, false), want)
				if u.Seq != want.GlobalSeq || len(u.Mutations) != 1 {
					t.Fatalf("%s for user %d = %+v", label, user, u)
				}
				assertBrowserCreate(t, label, &u.Mutations[0], want)
			}
		}
	}
	if u := h.written(enforceCtx(3, false), in.secret); len(u.Mutations) != 0 {
		t.Fatalf("a caller who may not see the clone received %+v", u)
	}

	out := cloneValuesForTest(t, h, staging.ID, in.secret.ID, in.plainValue.ID)
	msg = recvMsg(t, scoped)
	if msg.Snapshot.Present || len(msg.Events) != 1 || len(msg.Events[0].Mutations) != 2 {
		t.Fatalf("a viewer of the source alone received %+v, want the two deletes", msg)
	}
	for i, source := range []uint64{in.secret.ID, in.plainValue.ID} {
		if m := &msg.Events[0].Mutations[i]; m.Value.Delete == nil || m.EntityID() != source {
			t.Fatalf("a viewer of the source alone received %+v, want the delete of %d", m, source)
		}
	}
	if u := h.written(enforceCtx(2, false), out.secret); len(u.Mutations) != 0 {
		t.Fatalf("a caller who may not see the destination received %+v", u)
	}
}
