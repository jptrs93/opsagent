package secondary

import (
	"bytes"
	"context"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

func TestSessionTakesItsRowsItsMapAndItsLiveDeploymentsFromTheTree(t *testing.T) {
	const nodeID uint64 = 4
	ctx := context.Background()
	prefix := network.GeneratePrefix()
	tree := projection.NewTree()
	seq := int64(1)
	own := projection.Path{projection.BranchNodeExclusive, nodeID}
	scope := projection.NormalizeScope([]projection.Path{{projection.BranchCluster}, own})
	self := apigen.ClusterNetMapNode{NodeID: nodeID}
	selfPath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeSelf}
	livePath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeLive}
	assignedPath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeAssigned, 70}
	tree.Put(projection.Path{projection.BranchCluster}, prefix.Bytes())
	tree.Put(selfPath, self.Encode())
	tree.Put(projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeScope}, projection.EncodeScope(scope))
	tree.Hold(own)
	setLive := func(pairs ...apigen.LiveDeployment) {
		live := apigen.NodeDeployments{Live: pairs}
		tree.Put(livePath, live.Encode())
	}
	setLive(apigen.LiveDeployment{DeploymentID: 8, VolumeID: 8})
	row := testAssignment(70, 8, nodeID)
	row.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
	tree.Put(assignedPath, row.Encode())
	wire := func(frame *apigen.ProjectionFrame, err error) *apigen.NodeProjection {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		decoded, err := apigen.DecodeProjectionFrame(frame.Encode())
		if err != nil {
			t.Fatal(err)
		}
		return &apigen.NodeProjection{Seq: seq, Tree: apigen.Some(*decoded)}
	}
	update := func(changes ...projection.Change) *apigen.NodeProjection {
		t.Helper()
		return wire(projection.Update(tree, scope, seq, changes))
	}

	watermark := time.Unix(1700000000, 0).UTC()
	snapshot, err := projection.Snapshot(tree, scope, seq)
	if err != nil {
		t.Fatal(err)
	}
	snapshot.StatusWatermarks = []apigen.ProjectionWatermark{{InstanceID: 70, UpdatedAt: apigen.Some(watermark)}}
	sess := &primarySessionState{netMapSnapshotPending: true}
	frame, ok := sessionFrame(ctx, sess, nodeID, wire(snapshot, nil), true)
	if !ok || !frame.snapshot || frame.netMap == nil || frame.netMap.TargetNodeID != nodeID || frame.netMap.NodeChangedSeq != 1 {
		t.Fatalf("snapshot: ok=%v map=%+v err=%v", ok, frame.netMap, sess.treeErr)
	}
	if got, err := network.ParsePrefix(frame.netMap.UlaPrefix); err != nil || got != prefix {
		t.Fatalf("the assembled map carries prefix %v (%v), the tree holds %v", got, err, prefix)
	}
	if len(frame.netMap.Nodes) != 1 || frame.netMap.Nodes[0].NodeID != nodeID {
		t.Fatalf("the assembled map lists %+v, want the node itself", frame.netMap.Nodes)
	}
	if frame.deployments == nil || len(frame.deployments.Live) != 1 || frame.deployments.Live[0].DeploymentID != 8 || frame.deployments.Live[0].VolumeID != 8 {
		t.Fatalf("snapshot live deployments = %+v", frame.deployments)
	}
	if len(frame.instances) != 1 || frame.instances[0].Instance.ID != 70 || !frame.instances[0].StatusWatermark.Present || !frame.instances[0].StatusWatermark.Value.Equal(watermark) {
		t.Fatalf("snapshot instances = %+v", frame.instances)
	}

	seq = 2
	setLive(apigen.LiveDeployment{DeploymentID: 8, VolumeID: 8}, apigen.LiveDeployment{DeploymentID: 9, VolumeID: 5})
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: livePath}), false)
	if !ok || frame.snapshot || frame.netMap != nil || len(frame.instances) != 0 {
		t.Fatalf("a change of live deployments: ok=%v map=%+v instances=%d", ok, frame.netMap, len(frame.instances))
	}
	if frame.deployments == nil || len(frame.deployments.Live) != 2 || frame.deployments.Live[1].DeploymentID != 9 || frame.deployments.Live[1].VolumeID != 5 {
		t.Fatalf("live deployments after the update = %+v, want deployment 9 on volume 5", frame.deployments)
	}

	seq = 3
	self.UnderlayAddress = "10.0.0.7"
	tree.Put(selfPath, self.Encode())
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: selfPath}), false)
	if !ok || frame.netMap == nil || frame.netMap.NodeChangedSeq != 3 || frame.netMap.Nodes[0].UnderlayAddress != "10.0.0.7" || frame.deployments != nil {
		t.Fatalf("a change of the node's own entry: ok=%v map=%+v deployments=%+v", ok, frame.netMap, frame.deployments)
	}

	seq = 4
	row.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING
	tree.Put(assignedPath, row.Encode())
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: assignedPath}), false)
	if !ok || frame.netMap != nil || frame.deployments != nil || len(frame.instances) != 1 || frame.instances[0].Instance.State != row.Instance.State {
		t.Fatalf("a change of an assigned instance: ok=%v map=%+v instances=%+v", ok, frame.netMap, frame.instances)
	}

	seq = 5
	tree.Delete(assignedPath)
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: assignedPath[:3], Removed: true}), false)
	if !ok || frame.netMap != nil || len(frame.instances) != 1 || frame.instances[0].Instance.ID != 70 || frame.instances[0].Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		t.Fatalf("an instance that is no longer assigned: ok=%v err=%v instances=%+v", ok, sess.treeErr, frame.instances)
	}

	acmeOnly := &apigen.NodeProjection{Seq: 6, Acme: apigen.Some(apigen.AcmeState{Seq: 2})}
	frame, ok = sessionFrame(ctx, sess, nodeID, acmeOnly, false)
	if !ok || frame.acme == nil || frame.tree != nil || frame.netMap != nil || sess.treeErr != nil {
		t.Fatalf("a projection with only ACME state: ok=%v frame=%+v err=%v", ok, frame, sess.treeErr)
	}

	seq = 7
	setLive(apigen.LiveDeployment{DeploymentID: 9, VolumeID: 5})
	forged := update(projection.Change{Path: livePath})
	forged.Tree.Value.Root[0] ^= 1
	if _, ok = sessionFrame(ctx, sess, nodeID, forged, false); ok || sess.treeErr == nil {
		t.Fatal("a tree that does not hash to its root was applied")
	}

	bare := &primarySessionState{netMapSnapshotPending: true}
	if _, ok = sessionFrame(ctx, bare, nodeID, &apigen.NodeProjection{Seq: 8}, false); ok || bare.treeErr == nil {
		t.Fatal("an update with no tree and no ACME state was accepted")
	}
	bare = &primarySessionState{netMapSnapshotPending: true}
	if _, ok = sessionFrame(ctx, bare, nodeID, acmeOnly, true); ok || bare.treeErr == nil {
		t.Fatal("a snapshot with no tree was accepted")
	}
}

func assertStoredTree(t *testing.T, store *state.Service, sess *primarySessionState, nodeID uint64, stage string) {
	t.Helper()
	held := sess.follower.Held()
	stored, ok, err := store.StoredProjectionTree(nodeID)
	if err != nil || !ok {
		t.Fatalf("%s: stored tree: ok=%v err=%v", stage, ok, err)
	}
	if stored.Seq != held.Seq || stored.Tree.Root() != held.Tree.Root() {
		t.Fatalf("%s: stored tree at seq %d with root %x, the session holds seq %d with root %x", stage, stored.Seq, stored.Tree.Root(), held.Seq, held.Tree.Root())
	}
	want, got := held.Tree.Paths(), stored.Tree.Paths()
	if len(want) != len(got) {
		t.Fatalf("%s: stored tree has %d paths, the session holds %d", stage, len(got), len(want))
	}
	for key, value := range want {
		if other, ok := got[key]; !ok || !bytes.Equal(value, other) {
			t.Fatalf("%s: stored tree differs at %v", stage, projection.PathOf(key))
		}
	}
}

func TestSessionStoresThePrunedTreeItHolds(t *testing.T) {
	const nodeID uint64 = 4
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	store := state.Open(dbPath)
	defer func() { store.Close() }()
	prefix := network.GeneratePrefix()
	oldDefault := network.Default
	network.SetDefault(network.New(prefix, 0))
	t.Cleanup(func() { network.SetDefault(oldDefault) })
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 64), ctx: ctx}
	sess := &primarySessionState{netMapSnapshotPending: true}
	dispatch := func(stage string, snapshot bool, p *apigen.NodeProjection) {
		t.Helper()
		msg := &apigen.MsgToSecondary{NodeUpdate: apigen.Some(*p)}
		if snapshot {
			msg = &apigen.MsgToSecondary{NodeSnapshot: apigen.Some(*p)}
		}
		dispatchFromPrimary(ctx, out, store, newLogStreamTracker(), sess, msg, nodeID, nil, nil, nil, nil)
		if sess.treeErr != nil {
			t.Fatalf("%s: %v", stage, sess.treeErr)
		}
	}
	if _, ok, err := store.StoredProjectionTree(nodeID); ok || err != nil {
		t.Fatalf("a new store holds a tree: ok=%v err=%v", ok, err)
	}

	f := newTreeFixture(t, nodeID, prefix)
	f.setLive(8)
	f.assign(testAssignment(70, 8, nodeID))
	dispatch("snapshot", true, f.snapshot())
	assertStoredTree(t, store, sess, nodeID, "snapshot")

	dispatch("second instance", false, f.update(f.assign(testAssignment(71, 8, nodeID))))
	assertStoredTree(t, store, sess, nodeID, "second instance")

	row := testAssignment(70, 8, nodeID)
	row.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING
	dispatch("changed instance and live", false, f.update(f.assign(row), f.setLive(8, 9)))
	assertStoredTree(t, store, sess, nodeID, "changed instance and live")

	dispatch("one instance leaves", false, f.update(f.unassign(70)))
	assertStoredTree(t, store, sess, nodeID, "one instance leaves")

	dispatch("the last instance leaves", false, f.update(f.unassign(71)))
	assertStoredTree(t, store, sess, nodeID, "the last instance leaves")

	dispatch("an instance under a branch that was removed", false, f.update(f.assign(testAssignment(72, 9, nodeID))))
	assertStoredTree(t, store, sess, nodeID, "an instance under a branch that was removed")

	dispatch("a frame whose map is refused", false, f.update(f.setPrefix(network.GeneratePrefix()), f.assign(testAssignment(73, 9, nodeID))))
	if sess.treeStored {
		t.Fatal("a frame that was not applied counts as stored")
	}
	if ids := instanceIDs(store.FetchScheduledSnapshot(nil)); len(ids) != 1 || ids[0] != 72 {
		t.Fatalf("instances after a refused frame = %v, want [72]", ids)
	}
	dispatch("the frame after a refused one", false, f.update(f.setPrefix(prefix)))
	if !sess.treeStored {
		t.Fatal("the frame after a refused one was not stored")
	}
	assertStoredTree(t, store, sess, nodeID, "the frame after a refused one")

	store.Close()
	store = state.Open(dbPath)
	assertStoredTree(t, store, sess, nodeID, "after the database is opened again")

	sess = &primarySessionState{netMapSnapshotPending: true}
	f.unassign(72)
	dispatch("the snapshot of a new session", true, f.snapshot())
	assertStoredTree(t, store, sess, nodeID, "the snapshot of a new session")
}
