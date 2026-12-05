package webuihandler

import (
	"context"
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/grants"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
)

func TestWriteEndpointsReturnTheWrittenEntityUnderItsBlock(t *testing.T) {
	h, user := newAuthTestHandler(t)
	var err error
	if h.Authz, err = grants.Open(h.Store); err != nil {
		t.Fatal(err)
	}
	if _, err := seedGrant(h.Store, clusterAdminGrant(user.ID)); err != nil {
		t.Fatal(err)
	}
	ctx := apigen.Context{Ctx: context.Background(), User: user}
	created, err := createEntity(h, ctx, &apigen.PlainValue{Fs: apigen.PlainValueFs{Key: "app.conf"}, SpaceID: nodes.DefaultSpaceID, Value: "one"})
	if err != nil {
		t.Fatal(err)
	}
	seq, err := h.Store.Queries().LastBlockSeq(ctx)
	if err != nil {
		t.Fatal(err)
	}
	written := writtenEntity(created, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
	if written == nil || created.BlockSeq != seq {
		t.Fatalf("create response = %+v, want the value at block %d", created, seq)
	}
	id, cfg, meta := written.place.EntityID, written.entity.Value.PlainValue, written.meta
	if cfg == nil || cfg.Value != "one" || meta.Authorship.Version != 1 || written.place.Version != 1 || meta.CreatedTime != meta.Acceptance.Time || meta.BlockSeq() != created.BlockSeq || meta.Authorship.User() != user.ID || meta.Authorship.Session.Present {
		t.Fatalf("created config = %+v with metadata %+v", cfg, meta)
	}
	// A receipt of a value states the whole element: a removal of it, its id
	// leaf and a leaf for each version.
	element := statetree.Value(statetree.PlainValues, cfg.SpaceID, id)
	if sentOf(created).Len() != 3 || !created.Core.Value.Changes[0].Removed || !statetree.Path(created.Core.Value.Changes[0].Path).HasPrefix(element.Path) || len(created.Core.Value.Changes[0].Path) != len(element.Path) {
		t.Fatalf("the receipt does not state the whole element: %+v", created.Core.Value.Changes)
	}
	if _, err := h.plainValuesChange(ctx, id, func(p *apigen.PlainValue) { p.Value = "one" }); !errors.Is(err, WriteUnchangedErr) {
		t.Fatalf("no-op set = %v, want WriteUnchangedErr", err)
	}
	if after, _ := h.Store.Queries().LastBlockSeq(ctx); after != seq {
		t.Fatalf("no-op set wrote a block: %d -> %d", seq, after)
	}
	changed, err := h.plainValuesChange(ctx, id, func(p *apigen.PlainValue) { p.Value = "two" })
	if err != nil {
		t.Fatal(err)
	}
	if next := writtenEntity(changed, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE); next == nil || next.entity.Value.PlainValue.Value != "two" || next.place.Version != 2 || changed.BlockSeq != seq+1 || next.meta.CreatedTime != meta.CreatedTime {
		t.Fatalf("set response = %+v, want version 2 at block %d", changed, seq+1)
	}
	secret, err := h.PostV1SecretsCreate(ctx, &apigen.SecretCreateRequest{Key: "db", Value: []byte("x")})
	if err != nil {
		t.Fatal(err)
	}
	s := writtenEntity(secret, apigen.CoreEntityType_CORE_ENTITY_SECRET)
	if s == nil || s.entity.Value.Secret.Sealed.Present || s.meta.Authorship.Version != 1 {
		t.Fatalf("secret create response carries sealed bytes or no version: %+v", s)
	}
}

// A receipt is read after the commit, so it can be at a later block than the
// write. It states the element as the trees hold it at that block.
func TestAReceiptIsWithinWhatTheWriterTakes(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	created, err := createEntity(h, admin, &apigen.PlainValue{Fs: apigen.PlainValueFs{Key: "staging.conf"}, SpaceID: staging.ID, Value: "a"})
	if err != nil {
		t.Fatal(err)
	}
	if writtenEntity(created, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE) == nil {
		t.Fatalf("the admin's receipt holds no value: %+v", created)
	}
	const plainValue = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	id := writtenEntity(created, plainValue).place.EntityID
	frame := h.written(enforceCtx(3, false), plainValue, id)
	if sentOf(frame).Len() != 0 || frame.BlockSeq != created.BlockSeq {
		t.Fatalf("a writer that takes nothing of the element was sent %+v", frame)
	}
	if frame = h.writtenToWriter(enforceCtx(3, false), plainValue, id); writtenEntity(frame, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE) == nil {
		t.Fatalf("the receipt a writer always sees holds no value: %+v", frame)
	}
}
