package webuihandler

import (
	"fmt"
	"slices"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

type spaceEntities struct {
	deployment, instance, secret, plainValue, asset uint64
}

func (e spaceEntities) byType() map[apigen.CoreEntityType]uint64 {
	return map[apigen.CoreEntityType]uint64{
		apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:  e.deployment,
		apigen.CoreEntityType_CORE_ENTITY_INSTANCE:    e.instance,
		apigen.CoreEntityType_CORE_ENTITY_SECRET:      e.secret,
		apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE: e.plainValue,
		apigen.CoreEntityType_CORE_ENTITY_ASSET:       e.asset,
	}
}

func seedSpaceEntities(t *testing.T, h *Handler, spaceID uint64, tag string) spaceEntities {
	t.Helper()
	admin := enforceCtx(1, false)
	node := ensureTestNode(h.Store, "node-"+tag, "node-"+tag)
	dep := createTestDeployment(h.Store, "node-"+tag, spaceID, "dep-"+tag, ptr(remoteDeploymentSpec("nginx", hostNetworking())))
	inst := statetest.CreateInstance(h.Store, dep.Deployment.ID, dep.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	secret, err := h.Secrets.Create("secret-"+tag, []byte("s"), apigen.UserAuthor(1), spaceID, 0)
	if err != nil {
		t.Fatalf("create secret: %v", err)
	}
	plainValue, err := values.CreatePlainValue(h.Store, "config-"+tag, spaceID, 0, apigen.UserAuthor(1), "c")
	if err != nil {
		t.Fatalf("create config: %v", err)
	}
	asset, err := createTestAsset(h, admin, "asset-"+tag, spaceID, 0, []byte("blob-"+tag))
	if err != nil {
		t.Fatalf("create asset: %v", err)
	}
	return spaceEntities{dep.Deployment.ID, inst.ID, secret.SecretID, plainValue.PlainValueID, asset.AssetID}
}

func assertFoldHasOnly(t *testing.T, fold map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity, present, absent spaceEntities) {
	t.Helper()
	for typ, id := range present.byType() {
		if fold[typ][id] == nil {
			t.Fatalf("%v %d missing from the bootstrap: %v", typ, id, fold[typ])
		}
	}
	for typ, id := range absent.byType() {
		if fold[typ][id] != nil {
			t.Fatalf("%v %d from the hidden space leaked into the bootstrap", typ, id)
		}
	}
}

func TestSpaceScopedStreamSeesOnlyItsSpace(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	h.Assets = testAssetStore(t, h)
	visible := seedSpaceEntities(t, h, nodes.DefaultSpaceID, "default")
	hidden := seedSpaceEntities(t, h, staging.ID, "staging")

	f := followUser(t, h, 2)
	fold := f.fold()
	assertFoldHasOnly(t, fold, visible, hidden)
	for typ, ids := range fold {
		if want, ok := visible.byType()[typ]; ok && (len(ids) != 1 || ids[want] == nil) {
			t.Fatalf("%v bootstrap = %v, want only %d", typ, ids, want)
		}
	}
	if len(fold[apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS]) != 0 || fold[apigen.CoreEntityType_CORE_ENTITY_SPACE][staging.ID] != nil {
		t.Fatalf("the bootstrap holds a status or a space outside the scope: %v", fold)
	}

	// The deployment keeps a version an instance pins, so its delete arrives
	// as the version that deletes it.
	const deployment = apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	statetest.DeleteDeployment(h.Store, apigen.Context{}, visible.deployment)
	msgs := f.drain()
	var deleted bool
	for _, msg := range msgs {
		for _, leaf := range leavesOfChanges(frameOf(msg).Changes) {
			deleted = deleted || (leaf.place.EntityType == deployment && leaf.place.EntityID == visible.deployment && leaf.entity.Value.Deployment == nil)
		}
	}
	if !deleted || f.holds(deployment, visible.deployment) || f.snapshots != 1 {
		t.Fatalf("delete of a held deployment did not arrive as its last version: %+v", msgs)
	}
	f.assertCurrent("after the delete of a held deployment")

	statetest.DeleteDeployment(h.Store, apigen.Context{}, hidden.deployment)
	if msgs := f.drain(); len(msgs) != 0 {
		t.Fatalf("delete of a deployment outside the scope was sent: %+v", msgs)
	}

	if _, err := h.Authz.CreateGrant(clusterAdminGrant(2), h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	fold = f.fold()
	if f.snapshots != 1 {
		t.Fatal("a grant change sent a snapshot")
	}
	for typ, id := range hidden.byType() {
		if typ == deployment {
			continue
		}
		if fold[typ][id] == nil {
			t.Fatalf("%v %d still hidden after the grant: %v", typ, id, fold[typ])
		}
	}
	if fold[deployment][hidden.deployment] != nil || fold[deployment][visible.deployment] != nil {
		t.Fatal("deleted deployments are held as live after the grant")
	}
	f.assertCurrent("after the grant")
}

func TestStreamsOpenedDuringCommitsSeeEveryBlockOnce(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	const writers, perWriter = 4, 40
	startBlock := lastBlockSeq(t, h)
	var wg sync.WaitGroup
	var mu sync.Mutex
	created := map[uint64]int64{}
	start := make(chan struct{})
	for w := range writers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			<-start
			for i := range perWriter {
				event, err := values.CreatePlainValue(h.Store, fmt.Sprintf("c-%d-%d", w, i), nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), "v")
				if err != nil {
					t.Error(err)
					return
				}
				mu.Lock()
				created[event.PlainValueID] = event.Meta.BlockSeq()
				mu.Unlock()
			}
		}()
	}
	close(start)
	type stream struct {
		ch      <-chan *apigen.EventStreamMsg
		opening *apigen.EventStreamMsg
	}
	var streams []stream
	for k := range 6 {
		for lastBlockSeq(t, h) < startBlock+int64(k*15) {
			time.Sleep(time.Millisecond)
		}
		ch, opening := openTestEventStream(t, h, 1)
		streams = append(streams, stream{ch, opening})
	}
	wg.Wait()
	marker, err := values.CreatePlainValue(h.Store, "marker", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), "ready")
	if err != nil {
		t.Fatal(err)
	}
	const plainValue = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	for k, s := range streams {
		seen := map[uint64]int64{}
		for _, leaf := range leavesOfChanges(frameOf(s.opening).Changes) {
			if leaf.place.EntityType != plainValue {
				continue
			}
			if leaf.meta.BlockSeq() > s.opening.BlockSeq {
				t.Fatalf("stream %d: snapshot leaf at block %d above the opening block %d", k, leaf.meta.BlockSeq(), s.opening.BlockSeq)
			}
			seen[leaf.place.EntityID] = leaf.meta.BlockSeq()
		}
		last := s.opening.BlockSeq
		for seen[marker.PlainValueID] == 0 {
			msg := recvMsg(t, s.ch)
			if frameOf(msg).Snapshot {
				t.Fatalf("stream %d sent a second snapshot", k)
			}
			if msg.BlockSeq <= last || !msg.Frame.Present || msg.Frame.Value.BlockSeq != msg.BlockSeq {
				t.Fatalf("stream %d: live message at block %d after %d: %+v", k, msg.BlockSeq, last, msg)
			}
			last = msg.BlockSeq
			for _, leaf := range leavesOfChanges(msg.Frame.Value.Changes) {
				if leaf.place.EntityType != plainValue {
					continue
				}
				if prev, dup := seen[leaf.place.EntityID]; dup {
					t.Fatalf("stream %d: config %d delivered twice (block %d and %d)", k, leaf.place.EntityID, prev, msg.BlockSeq)
				}
				if leaf.meta.BlockSeq() != msg.BlockSeq {
					t.Fatalf("stream %d: a leaf written at block %d arrived in the frame of block %d", k, leaf.meta.BlockSeq(), msg.BlockSeq)
				}
				seen[leaf.place.EntityID] = msg.BlockSeq
			}
		}
		delete(seen, marker.PlainValueID)
		for id, seq := range created {
			got, ok := seen[id]
			if !ok || got != seq {
				t.Fatalf("stream %d: config %d created at block %d seen at %d (%v)", k, id, seq, got, ok)
			}
		}
		for id := range seen {
			if _, ok := created[id]; !ok {
				t.Fatalf("stream %d: unknown plain value %d delivered", k, id)
			}
		}
	}
}

// A move is a clone under a new id and a delete, in one write. A viewer
// receives the leaves of the object in the space it takes and a removal of
// the one it held, and never the object of a space it does not take.
func TestAMoveReachesEachViewerAsTheLeavesOrTheRemovalItMaySee(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	secret, err := h.Secrets.Create("moved", []byte("s"), apigen.UserAuthor(1), staging.ID, 0)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := h.Secrets.SetWithDeploymentUpdates(secret.SecretID, []byte("s2"), apigen.UserAuthor(1), false, nil, nil); err != nil {
		t.Fatal(err)
	}
	const kind = apigen.CoreEntityType_CORE_ENTITY_SECRET
	scoped, all := followUser(t, h, 2), followUser(t, h, 1)
	expect := func(who string, f *testFollower, put, removed []uint64) {
		t.Helper()
		msgs := f.drain()
		if len(msgs) != 1 || frameOf(msgs[0]).Snapshot {
			t.Fatalf("%s: a move sent a snapshot or %d messages, want one frame", who, len(msgs))
		}
		var puts []uint64
		for id := range foldMsg(msgs[0], kind) {
			puts = append(puts, id)
		}
		if got := f.lost(kind); !slices.Equal(puts, put) || !slices.Equal(got, removed) {
			t.Fatalf("%s: the frame puts secrets %v and removes %v, want %v and %v", who, puts, got, put, removed)
		}
		f.assertCurrent(who)
	}

	in, err := h.secretsMove(admin, &apigen.SecretMoveRequest{SecretID: secret.SecretID, SpaceID: apigen.Some(nodes.DefaultSpaceID)})
	if err != nil {
		t.Fatal(err)
	}
	if in.SecretID == secret.SecretID || in.SpaceID() != nodes.DefaultSpaceID || in.ValueVersion != 1 {
		t.Fatalf("receipt = secret %d in space %d at version %d, want a new id in space %d at version 1", in.SecretID, in.SpaceID(), in.ValueVersion, nodes.DefaultSpaceID)
	}
	expect("viewer of the destination", scoped, []uint64{in.SecretID}, nil)
	expect("viewer of both", all, []uint64{in.SecretID}, []uint64{secret.SecretID})

	out, err := h.secretsMove(admin, &apigen.SecretMoveRequest{SecretID: in.SecretID, SpaceID: apigen.Some(staging.ID)})
	if err != nil {
		t.Fatal(err)
	}
	expect("viewer of the source", scoped, nil, []uint64{in.SecretID})
	expect("viewer of both", all, []uint64{out.SecretID}, []uint64{in.SecretID})

	if held := visibleOpening(t, h, enforceCtx(2, false))[kind]; len(held) != 0 {
		t.Fatalf("an opening for the viewer of the source alone holds secrets %v", held)
	}
}
