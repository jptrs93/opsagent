package webuihandler

import (
	"context"
	"encoding/json"
	"fmt"
	"reflect"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/viewscope"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// entityFold is the entities a viewer holds by type and id. A deployment or
// a value is its newest version, and a deployment whose newest version
// deletes it is left out.
type entityFold = map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity

// The decoder of the browser refuses a path element above this.
const maxBrowserInteger = 1<<53 - 1

type heldLeaf struct {
	place  apigen.StatePlace
	entity apigen.CoreEntity
	meta   apigen.WriteMetadata
}

func decodeLeaf(tree apigen.StateTree, path []uint64, leaf []byte) (heldLeaf, bool) {
	place := apigen.PlaceOf(tree, path)
	if place.Kind != apigen.StatePlaceEntity {
		return heldLeaf{}, false
	}
	decoded, err := apigen.DecodeStateLeaf(leaf)
	if err != nil {
		panic(err)
	}
	entity, meta, ok := statetree.EntityOf(&decoded.Value)
	if !ok {
		panic("a leaf at the place of an entity holds none")
	}
	return heldLeaf{place: place, entity: entity, meta: meta}, true
}

func foldLeaves(leaves []heldLeaf) entityFold {
	slices.SortStableFunc(leaves, func(a, b heldLeaf) int { return int(a.place.Version) - int(b.place.Version) })
	out := entityFold{}
	for i := range leaves {
		l := &leaves[i]
		byID := out[l.place.EntityType]
		if byID == nil {
			byID = map[uint64]*apigen.CoreEntity{}
			out[l.place.EntityType] = byID
		}
		if reflect.DeepEqual(l.entity.Value, apigen.CoreEntityValueOneof{}) {
			delete(byID, l.place.EntityID)
			continue
		}
		byID[l.place.EntityID] = &l.entity
	}
	return out
}

func leavesOfFrame(frame *apigen.BlockFrame) []heldLeaf {
	var out []heldLeaf
	sentOf(frame).Each(func(tree apigen.StateTree, c *apigen.StateChange) {
		if c.Removed {
			return
		}
		if leaf, ok := decodeLeaf(tree, c.Path, c.Leaf); ok {
			out = append(out, leaf)
		}
	})
	return out
}

// sentOf is the changes a block frame holds.
func sentOf(frame *apigen.BlockFrame) *statetree.Sent {
	if frame == nil {
		return &statetree.Sent{}
	}
	return &statetree.Sent{Core: frame.Core.Value.Changes, Reported: frame.Reported.Value.Changes}
}

func leavesOfHeld(held statetree.Held) []heldLeaf {
	var out []heldLeaf
	held.Each(func(r statetree.Ref, raw []byte) {
		if leaf, ok := decodeLeaf(r.Tree, r.Path, raw); ok {
			out = append(out, leaf)
		}
	})
	return out
}

// frameOf is the block frame of a message, and an empty one for a message
// that holds none.
func frameOf(msg *apigen.EventStreamMsg) *apigen.BlockFrame {
	if msg == nil || !msg.Block.Present {
		return &apigen.BlockFrame{}
	}
	return &msg.Block.Value
}

func hasFrames(msg *apigen.EventStreamMsg) bool { return msg.Block.Present }

// foldOpening is the entities the frame of a message states.
func foldOpening(msg *apigen.EventStreamMsg) entityFold {
	return foldLeaves(leavesOfFrame(frameOf(msg)))
}

func foldMsg(msg *apigen.EventStreamMsg, typ apigen.CoreEntityType) map[uint64]*apigen.CoreEntity {
	return foldOpening(msg)[typ]
}

// writtenLeaf is the newest leaf of a type in a receipt.
func writtenLeaf(frame *apigen.BlockFrame, typ apigen.CoreEntityType) *heldLeaf {
	if frame == nil {
		return nil
	}
	var out *heldLeaf
	for _, leaf := range leavesOfFrame(frame) {
		if leaf.place.EntityType == typ && (out == nil || leaf.place.Version >= out.place.Version) {
			out = &leaf
		}
	}
	return out
}

// visibleOpening is what the caller's browser holds after the snapshot of
// its event stream.
func visibleOpening(t *testing.T, h *Handler, ctx apigen.Context) entityFold {
	t.Helper()
	msg, err := h.PostV1GlobalEvents(ctx, &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatal(err)
	}
	if !hasFrames(msg) {
		t.Fatalf("the events answer carries no snapshot: %+v", msg)
	}
	return foldOpening(msg)
}

func (h *Handler) nodeAccessList(ctx apigen.Context) apigen.NodeAccessList {
	var out apigen.NodeAccessList
	h.Store.View(func() {
		trees := h.Store.Trees()
		out = viewscope.NodeAccess(trees, h.viewerLocked(ctx, trees))
	})
	return out
}

// testFollower is a viewer of the state trees: it applies the message of
// every commit in order. A commit hands its message to a subscriber before
// it returns, so after a write nothing is in flight.
type testFollower struct {
	coreSeq, reportedSeq uint64
	t                    *testing.T
	h                    *Handler
	ctx                  apigen.Context
	updates              chan *apigen.EventStreamMsg
	held                 statetree.Held
	blockSeq             int64
	nodeAccess           apigen.Maybe[apigen.NodeAccessList]
	lostByType           map[apigen.CoreEntityType][]uint64
}

// lost is the ids of the entities of a type that the messages of the last
// drain took from the follower. A frame may remove a path above an entity,
// so the ids are read from what the follower held.
func (f *testFollower) lost(typ apigen.CoreEntityType) []uint64 { return f.lostByType[typ] }

func followAs(t *testing.T, h *Handler, ctx apigen.Context) *testFollower {
	t.Helper()
	f := &testFollower{t: t, h: h, ctx: ctx, held: statetree.Held{}}
	follower := &treeFollower{h: h, ctx: ctx}
	opening, updates, unsubscribe := state.Subscribe(h.Store, follower.open, follower.step)
	t.Cleanup(unsubscribe)
	f.updates = updates
	if !hasFrames(opening) {
		t.Fatalf("a stream does not open with a snapshot at its block: %+v", opening)
	}
	f.apply(opening)
	return f
}

func followUser(t *testing.T, h *Handler, userID uint64) *testFollower {
	t.Helper()
	return followAs(t, h, apigen.Context{Ctx: context.Background(), User: &apigen.User{ID: userID}})
}

func (f *testFollower) apply(msg *apigen.EventStreamMsg) {
	f.t.Helper()
	if msg.BlockSeq < f.blockSeq {
		f.t.Fatalf("a message at block %d followed one at %d", msg.BlockSeq, f.blockSeq)
	}
	f.blockSeq = msg.BlockSeq
	if msg.NodeAccess.Present {
		f.nodeAccess = msg.NodeAccess
	}
	if !hasFrames(msg) {
		return
	}
	block := &msg.Block.Value
	if block.BlockSeq != msg.BlockSeq || block.Time == 0 {
		f.t.Fatalf("a block frame at block %d and time %d in a message at block %d", block.BlockSeq, block.Time, msg.BlockSeq)
	}
	if !block.Core.Present && !block.Reported.Present {
		f.t.Fatalf("a block frame at block %d holds no frame", block.BlockSeq)
	}
	if block.Core.Present && block.Core.Value.WriteSeq < f.coreSeq || block.Reported.Present && block.Reported.Value.WriteSeq < f.reportedSeq {
		f.t.Fatalf("a frame at event %d of core and %d of reported followed one at %d and %d", block.Core.Value.WriteSeq, block.Reported.Value.WriteSeq, f.coreSeq, f.reportedSeq)
	}
	if block.Core.Present {
		f.coreSeq = block.Core.Value.WriteSeq
	}
	if block.Reported.Present {
		f.reportedSeq = block.Reported.Value.WriteSeq
	}
	sentOf(frameOf(msg)).Each(func(_ apigen.StateTree, change *apigen.StateChange) {
		for _, key := range change.Path {
			if key > maxBrowserInteger {
				f.t.Fatalf("path %v holds %d, which a browser cannot read as a number", change.Path, key)
			}
		}
	})
	f.held.Apply(sentOf(frameOf(msg)))
}

// drain applies the messages of the commits so far and returns them.
func (f *testFollower) drain() []*apigen.EventStreamMsg {
	f.t.Helper()
	var out []*apigen.EventStreamMsg
	var before entityFold
	for {
		select {
		case msg, ok := <-f.updates:
			if !ok {
				f.t.Fatal("the subscription was closed")
			}
			if before == nil {
				before = foldLeaves(leavesOfHeld(f.held))
			}
			f.apply(msg)
			out = append(out, msg)
			continue
		default:
		}
		if before == nil {
			return out
		}
		after := foldLeaves(leavesOfHeld(f.held))
		f.lostByType = map[apigen.CoreEntityType][]uint64{}
		for typ, byID := range before {
			for id := range byID {
				if after[typ][id] == nil {
					f.lostByType[typ] = append(f.lostByType[typ], id)
				}
			}
			slices.Sort(f.lostByType[typ])
		}
		return out
	}
}

func (f *testFollower) fold() entityFold {
	f.t.Helper()
	f.drain()
	return foldLeaves(leavesOfHeld(f.held))
}

func (f *testFollower) holds(typ apigen.CoreEntityType, id uint64) bool {
	f.t.Helper()
	return f.fold()[typ][id] != nil
}

// assertCurrent checks the follower holds what a viewer that opens now is
// sent, leaf for leaf.
func (f *testFollower) assertCurrent(step string) {
	f.t.Helper()
	f.drain()
	msg, err := f.h.PostV1GlobalEvents(f.ctx, &apigen.EventStreamRequest{})
	if err != nil {
		f.t.Fatal(err)
	}
	want := statetree.Held{}
	want.Apply(sentOf(frameOf(msg)))
	if reflect.DeepEqual(map[string][]byte(f.held), map[string][]byte(want)) {
		return
	}
	describe := func(h statetree.Held) (out string) {
		h.Each(func(r statetree.Ref, leaf []byte) {
			out += fmt.Sprintf("\n  %v %v %s", r.Tree, []uint64(r.Path), statetree.DescribeLeaf(leaf))
		})
		return out
	}
	f.t.Fatalf("%s: the follower holds%s\na viewer that opens now is sent%s", step, describe(f.held), describe(want))
}

// heldOf lists the entities of a type in the caller's snapshot by id. A
// client reads these from its stream; the list endpoints are gone.
func heldOf[T any](t *testing.T, h *Handler, ctx apigen.Context, typ apigen.CoreEntityType, pick func(*apigen.CoreEntity) *T) []T {
	t.Helper()
	byID := visibleOpening(t, h, ctx)[typ]
	ids := make([]uint64, 0, len(byID))
	for id := range byID {
		ids = append(ids, id)
	}
	slices.Sort(ids)
	out := make([]T, 0, len(ids))
	for _, id := range ids {
		out = append(out, *pick(byID[id]))
	}
	return out
}

func heldGrants(t *testing.T, h *Handler, ctx apigen.Context) []apigen.AuthzGrant {
	t.Helper()
	return heldOf(t, h, ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, func(e *apigen.CoreEntity) *apigen.AuthzGrant { return e.Value.AuthzGrant })
}

func heldGrantTemplates(t *testing.T, h *Handler, ctx apigen.Context) []apigen.AuthzGrantTemplate {
	t.Helper()
	return heldOf(t, h, ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, func(e *apigen.CoreEntity) *apigen.AuthzGrantTemplate { return e.Value.AuthzGrantTemplate })
}

func heldAssetDirectories(t *testing.T, h *Handler, ctx apigen.Context) []apigen.AssetDirectory {
	t.Helper()
	return heldOf(t, h, ctx, apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, func(e *apigen.CoreEntity) *apigen.AssetDirectory { return e.Value.AssetDirectory })
}

func heldVaultDirectories(t *testing.T, h *Handler, ctx apigen.Context) []apigen.VaultDirectory {
	t.Helper()
	return heldOf(t, h, ctx, apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, func(e *apigen.CoreEntity) *apigen.VaultDirectory { return e.Value.VaultDirectory })
}

func heldAgentSessions(t *testing.T, h *Handler, ctx apigen.Context) []apigen.AgentSession {
	t.Helper()
	return heldOf(t, h, ctx, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, func(e *apigen.CoreEntity) *apigen.AgentSession { return e.Value.AgentSession })
}

func heldUserSessions(t *testing.T, h *Handler, ctx apigen.Context) []apigen.UserSession {
	t.Helper()
	return heldOf(t, h, ctx, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, func(e *apigen.CoreEntity) *apigen.UserSession { return e.Value.UserSession })
}

// frameText is a frame as its JSON form, for a failure message.
func frameText(msgs ...*apigen.EventStreamMsg) string {
	var out []*apigen.BlockFrame
	for _, msg := range msgs {
		out = append(out, frameOf(msg))
	}
	raw, err := json.Marshal(out)
	if err != nil {
		return err.Error()
	}
	return string(raw)
}
