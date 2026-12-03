package secondary

import (
	"bytes"
	"context"
	"path/filepath"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/netmapstate"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

func TestSessionTakesItsRowsItsMapAndItsLiveDeploymentsFromTheTree(t *testing.T) {
	const nodeID uint64 = 4
	ctx := context.Background()
	prefix := network.GeneratePrefix()
	tree := projection.NewTree()
	blockSeq := int64(1)
	own := projection.Path{projection.BranchNodeExclusive, nodeID}
	acmePath := projection.AcmeHostnamePath("app.example.test")
	scope := projection.NormalizeScope([]projection.Path{{projection.BranchCluster}, own, acmePath})
	self := apigen.ProjectionPeer{NodeID: nodeID, WgPublicKey: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=", WgListenPort: 51833}
	selfPath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeSelf}
	livePath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeLive}
	assignedPath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeAssigned, 70}
	tree.Put(projection.Path{projection.BranchCluster}, prefix.Bytes())
	tree.Put(selfPath, self.Encode())
	tree.Put(projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeScope}, projection.EncodeScope(scope))
	tree.Hold(own)
	tree.Hold(acmePath)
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
		return &apigen.NodeProjection{BlockSeq: blockSeq, Tree: apigen.Some(*decoded)}
	}
	update := func(changes ...projection.Change) *apigen.NodeProjection {
		t.Helper()
		return wire(projection.Update(tree, scope, blockSeq, changes))
	}

	watermark := time.Unix(1700000000, 0).UTC()
	snapshot, snapshotErr := projection.Snapshot(tree, scope, blockSeq)
	if err := snapshotErr; err != nil {
		t.Fatal(err)
	}
	snapshot.StatusWatermarks = []apigen.ProjectionWatermark{{InstanceID: 70, UpdatedAt: apigen.Some(watermark)}}
	sess := &primarySessionState{}
	frame, ok := sessionFrame(ctx, sess, nodeID, wire(snapshot, nil), true)
	if !ok || !frame.snapshot || !frame.netChanged || frame.blockSeq != 1 {
		t.Fatalf("snapshot: ok=%v frame=%+v err=%v", ok, frame, sess.treeErr)
	}
	net, err := sess.follower.Net()
	if err != nil || net.BlockSeq != 1 || net.Remote.Topology.LocalNodeID != int32(nodeID) {
		t.Fatalf("the network of the snapshot: %+v err=%v", net, err)
	}
	if net.Prefix != prefix || net.Remote.Topology.Prefix != prefix {
		t.Fatalf("the network carries prefix %v, the tree holds %v", net.Prefix, prefix)
	}
	if len(net.Remote.Topology.Peers) != 0 || len(net.Remote.Topology.Routes) != 0 || net.Remote.Topology.LocalWGPort != 51833 {
		t.Fatalf("the network lists %+v, want the node itself and no peer", net.Remote.Topology)
	}
	if frame.deployments == nil || len(frame.deployments.Live) != 1 || frame.deployments.Live[0].DeploymentID != 8 || frame.deployments.Live[0].VolumeID != 8 {
		t.Fatalf("snapshot live deployments = %+v", frame.deployments)
	}
	if len(frame.instances) != 1 || frame.instances[0].Instance.ID != 70 || !frame.instances[0].StatusWatermark.Present || !frame.instances[0].StatusWatermark.Value.Equal(watermark) {
		t.Fatalf("snapshot instances = %+v", frame.instances)
	}

	blockSeq = 2
	setLive(apigen.LiveDeployment{DeploymentID: 8, VolumeID: 8}, apigen.LiveDeployment{DeploymentID: 9, VolumeID: 5})
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: livePath}), false)
	if !ok || frame.snapshot || frame.netChanged || len(frame.instances) != 0 {
		t.Fatalf("a change of live deployments: ok=%v netChanged=%v instances=%d", ok, frame.netChanged, len(frame.instances))
	}
	if frame.deployments == nil || len(frame.deployments.Live) != 2 || frame.deployments.Live[1].DeploymentID != 9 || frame.deployments.Live[1].VolumeID != 5 {
		t.Fatalf("live deployments after the update = %+v, want deployment 9 on volume 5", frame.deployments)
	}

	blockSeq = 3
	self.UnderlayAddress = "10.0.0.7"
	self.WgListenPort = 51900
	tree.Put(selfPath, self.Encode())
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: selfPath}), false)
	net, err = sess.follower.Net()
	if !ok || !frame.netChanged || frame.blockSeq != 3 || err != nil || net.BlockSeq != 3 || net.Remote.Topology.LocalWGPort != 51900 || frame.deployments != nil {
		t.Fatalf("a change of the node's own entry: ok=%v frame=%+v net=%+v err=%v", ok, frame, net, err)
	}

	blockSeq = 4
	row.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING
	tree.Put(assignedPath, row.Encode())
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: assignedPath}), false)
	if !ok || frame.netChanged || frame.deployments != nil || len(frame.instances) != 1 || frame.instances[0].Instance.State != row.Instance.State {
		t.Fatalf("a change of an assigned instance: ok=%v netChanged=%v instances=%+v", ok, frame.netChanged, frame.instances)
	}

	blockSeq = 5
	tree.Delete(assignedPath)
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: assignedPath[:3], Removed: true}), false)
	if !ok || frame.netChanged || len(frame.instances) != 1 || frame.instances[0].Instance.ID != 70 || frame.instances[0].Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		t.Fatalf("an instance that is no longer assigned: ok=%v err=%v instances=%+v", ok, sess.treeErr, frame.instances)
	}

	blockSeq = 6
	attempt := apigen.AcmeIssuanceAttempt{Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: nodeID, AnsweringNodes: []uint64{nodeID}, State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED}
	attemptPath := append(slices.Clone(acmePath), projection.AcmeAttempts, 31)
	tree.Put(attemptPath, attempt.Encode())
	frame, ok = sessionFrame(ctx, sess, nodeID, update(projection.Change{Path: attemptPath}), false)
	if !ok || !frame.acmeChanged || frame.netChanged || len(frame.instances) != 0 || frame.deployments != nil {
		t.Fatalf("a change of an attempt: ok=%v frame=%+v err=%v", ok, frame, sess.treeErr)
	}
	if len(frame.acme) != 1 || frame.acme[0].ID != 31 || frame.acme[0].Hostname != "app.example.test" {
		t.Fatalf("attempts of the frame = %+v", frame.acme)
	}

	blockSeq = 7
	setLive(apigen.LiveDeployment{DeploymentID: 9, VolumeID: 5})
	forged := update(projection.Change{Path: livePath})
	forged.Tree.Value.Root[0] ^= 1
	if _, ok = sessionFrame(ctx, sess, nodeID, forged, false); ok || sess.treeErr == nil {
		t.Fatal("a tree that does not hash to its root was applied")
	}

	bare := &primarySessionState{}
	if _, ok = sessionFrame(ctx, bare, nodeID, &apigen.NodeProjection{BlockSeq: 8}, false); ok || bare.treeErr == nil {
		t.Fatal("an update with no tree was accepted")
	}
	bare = &primarySessionState{}
	if _, ok = sessionFrame(ctx, bare, nodeID, &apigen.NodeProjection{BlockSeq: 8}, true); ok || bare.treeErr == nil {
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
	if stored.BlockSeq != held.BlockSeq || stored.Tree.Root() != held.Tree.Root() {
		t.Fatalf("%s: stored tree at block %d with root %x, the session holds block %d with root %x", stage, stored.BlockSeq, stored.Tree.Root(), held.BlockSeq, held.Tree.Root())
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
	sess := &primarySessionState{}
	netMaps := netmapstate.NewHolder()
	dispatch := func(stage string, snapshot bool, p *apigen.NodeProjection) {
		t.Helper()
		msg := &apigen.MsgToSecondary{NodeUpdate: apigen.Some(*p)}
		if snapshot {
			msg = &apigen.MsgToSecondary{NodeSnapshot: apigen.Some(*p)}
		}
		dispatchFromPrimary(ctx, out, store, newLogStreamTracker(), sess, msg, nodeID, nil, netMaps, nil, nil)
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

	held := netMaps.Get()
	if held == nil || held.BlockSeq != 1 || held.Prefix != prefix {
		t.Fatalf("the network held after the snapshot = %+v, want the one read at block 1", held)
	}
	for len(out.ch) > 0 {
		<-out.ch
	}
	other := f.update(f.setPrefix(network.GeneratePrefix()), f.assign(testAssignment(73, 9, nodeID)))
	dispatch("a frame whose network the node does not program", false, other)
	assertStoredTree(t, store, sess, nodeID, "a frame whose network the node does not program")
	if ids := instanceIDs(store.FetchScheduledSnapshot(nil)); len(ids) != 2 || ids[0] != 72 || ids[1] != 73 {
		t.Fatalf("instances after a frame whose network the node does not program = %v, want [72 73]", ids)
	}
	status := nextNetStatus(t, out)
	if status.PersistedBlockSeq != other.BlockSeq || status.AppliedBlockSeq != 0 || status.ReconciliationError == "" {
		t.Fatalf("the status of a frame with another cluster prefix = %+v, want it stored at %d and not applied", status, other.BlockSeq)
	}
	if netMaps.Get() != held {
		t.Fatalf("a network the node does not program replaced the one it holds: %+v", netMaps.Get())
	}
	back := f.update(f.setPrefix(prefix))
	dispatch("the frame after it", false, back)
	assertStoredTree(t, store, sess, nodeID, "the frame after it")
	if status := nextNetStatus(t, out); status.PersistedBlockSeq != back.BlockSeq {
		t.Fatalf("the status of the frame after it = %+v, want it stored at %d", status, back.BlockSeq)
	}
	if now := netMaps.Get(); now == nil || now.BlockSeq != back.BlockSeq || now.Prefix != prefix {
		t.Fatalf("the network held after the frame that follows = %+v, want the one read at block %d", now, back.BlockSeq)
	}

	store.Close()
	store = state.Open(dbPath)
	assertStoredTree(t, store, sess, nodeID, "after the database is opened again")

	sess = &primarySessionState{}
	f.unassign(72)
	dispatch("the snapshot of a new session", true, f.snapshot())
	assertStoredTree(t, store, sess, nodeID, "the snapshot of a new session")
}
