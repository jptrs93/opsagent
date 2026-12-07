package core

import (
	"bytes"
	"context"
	"path/filepath"
	"reflect"
	"slices"
	"sync"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

func testAssignment(id, deploymentID, nodeID uint64) apigen.NodeInstance {
	return apigen.NodeInstance{
		Instance: apigen.Instance{
			ID: id, NodeID: nodeID, Deployment: apigen.DeploymentRef{DeploymentID: deploymentID, Version: 1},
			State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING,
		},
		Config: apigen.DeploymentRecord{
			Deployment: apigen.Deployment{
				ID:         deploymentID,
				Name:       "app",
				Scheduling: apigen.DedicatedScheduling(false, nodeID),
				Spec: apigen.DeploymentSpec{
					Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
						Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
						Runtime:         apigen.ContainerRuntime{User: "1000"},
						UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
					}}},
					Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST},
				},
			},
			Metadata: apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 1}},
		},
	}
}

func instanceIDs(states []apigen.InstanceState) []uint64 {
	out := make([]uint64, 0, len(states))
	for _, s := range states {
		out = append(out, s.Instance.ID)
	}
	slices.Sort(out)
	return out
}

type recordingReconciler struct {
	mu      sync.Mutex
	applied []apigen.DesiredState
}

func (r *recordingReconciler) Apply(d apigen.DesiredState) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.applied = append(r.applied, d)
}

// take returns the one desired state handed to the reconciler since the
// last take.
func (r *recordingReconciler) take(t *testing.T) apigen.DesiredState {
	t.Helper()
	r.mu.Lock()
	defer r.mu.Unlock()
	if len(r.applied) != 1 {
		t.Fatalf("the reconciler was handed %d desired states, want one", len(r.applied))
	}
	d := r.applied[0]
	r.applied = nil
	return d
}

func (r *recordingReconciler) none(t *testing.T) {
	t.Helper()
	r.mu.Lock()
	defer r.mu.Unlock()
	if len(r.applied) != 0 {
		t.Fatalf("the reconciler was handed %+v, want nothing", r.applied)
	}
}

// testCore is a core over a database of its own with no data component
// and a reconciler that records what it is handed.
type testCore struct {
	*Core
	rec *recordingReconciler
}

func newTestCore(t *testing.T, nodeID uint64, dbPath string) *testCore {
	t.Helper()
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	c := newCore(ctx, Config{}, state.Open(dbPath), nodeID)
	c.align = func([]apigen.InstanceState) {}
	c.provided.AcmeWrites = &SessionWrites{}
	rec := &recordingReconciler{}
	c.reconciler = rec
	return &testCore{Core: c, rec: rec}
}

// newSession opens a session with no connection; what it sends waits in its
// outbox.
func (tc *testCore) newSession() *session {
	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 64), ctx: tc.ctx}
	sess := tc.openSession(out)
	tc.sessMu.Lock()
	tc.sess = sess
	tc.sessMu.Unlock()
	return sess
}

// frame follows a frame of the primary and returns the desired state the
// core handed the reconciler.
func (tc *testCore) frame(t *testing.T, sess *session, p *apigen.NodeProjection) apigen.DesiredState {
	t.Helper()
	if err := sess.applyProjection(tc.ctx, p); err != nil {
		t.Fatal(err)
	}
	return tc.rec.take(t)
}

func nextNetStatus(t *testing.T, out *outbox) apigen.NetMapStatus {
	t.Helper()
	for {
		select {
		case msg := <-out.ch:
			if msg.NetMapStatus.Present {
				return msg.NetMapStatus.Value
			}
		default:
			t.Fatal("no network status was sent")
		}
	}
}

func assertStoredTree(t *testing.T, store *state.Service, sess *session, nodeID uint64, stage string) {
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

func TestTheCoreHandsTheReconcilerWhatAFrameChanged(t *testing.T) {
	const nodeID uint64 = 4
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
	tc := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	sess := tc.newSession()

	snapshot, err := projection.Snapshot(tree, scope, blockSeq)
	if err != nil {
		t.Fatal(err)
	}
	snapshot.StatusWatermarks = []apigen.ProjectionWatermark{{InstanceID: 70, Version: 6}}
	d := tc.frame(t, sess, wire(snapshot, nil))
	if !d.Snapshot || d.Stored || d.BlockSeq != 1 || d.NodeID != nodeID || !bytes.Equal(d.Prefix, prefix.Bytes()) {
		t.Fatalf("the desired state of a snapshot: %+v", d)
	}
	if !d.Net.Present || d.Net.Value.BlockSeq != 1 || !bytes.Equal(d.Net.Value.Prefix, prefix.Bytes()) || d.Net.Value.LocalWgPort != 51833 || len(d.Net.Value.Peers) != 0 {
		t.Fatalf("the network of the snapshot: %+v", d.Net)
	}
	if !d.Live.Present || len(d.Live.Value.Live) != 1 || d.Live.Value.Live[0].DeploymentID != 8 || d.Live.Value.Live[0].VolumeID != 8 {
		t.Fatalf("the live deployments of the snapshot: %+v", d.Live)
	}
	if len(d.Instances) != 1 || d.Instances[0].Instance.ID != 70 || d.Instances[0].Status.Present {
		t.Fatalf("the instances of the snapshot: %+v", d.Instances)
	}
	if !d.Acme.Present || !d.Acme.Value.Live || len(d.Acme.Value.Attempts) != 0 {
		t.Fatalf("the attempts of the snapshot: %+v", d.Acme)
	}
	encoded, err := d.EncodeChecked()
	if err != nil {
		t.Fatalf("the desired state of a snapshot does not encode: %v", err)
	}
	if decoded, err := apigen.DecodeDesiredState(encoded); err != nil || !bytes.Equal(decoded.Encode(), encoded) {
		t.Fatalf("the desired state of a snapshot does not decode to itself: %v", err)
	}
	tc.store.WriteStatus(apigen.InstanceStatus{InstanceID: 70, Runner: apigen.Some(apigen.RunnerStatus{NumberOfRestarts: 3})})
	if got := tc.store.StatusesAbove(70, 6); len(got) != 1 || got[0].Version != 7 {
		t.Fatalf("the status after a snapshot that holds version 6: %+v, want version 7", got)
	}
	assertStoredTree(t, tc.store, sess, nodeID, "snapshot")

	blockSeq = 2
	setLive(apigen.LiveDeployment{DeploymentID: 8, VolumeID: 8}, apigen.LiveDeployment{DeploymentID: 9, VolumeID: 5})
	d = tc.frame(t, sess, update(projection.Change{Path: livePath}))
	if d.Snapshot || d.Net.Present || d.Acme.Present || len(d.Instances) != 0 || !d.Live.Present || len(d.Live.Value.Live) != 2 || d.Live.Value.Live[1].VolumeID != 5 {
		t.Fatalf("a change of live deployments: %+v", d)
	}

	blockSeq = 3
	self.UnderlayAddress = "10.0.0.7"
	self.WgListenPort = 51900
	tree.Put(selfPath, self.Encode())
	d = tc.frame(t, sess, update(projection.Change{Path: selfPath}))
	if !d.Net.Present || d.Net.Value.BlockSeq != 3 || d.Net.Value.LocalWgPort != 51900 || d.Live.Present || len(d.Instances) != 0 || len(d.Prefix) != 0 {
		t.Fatalf("a change of the node's own entry: %+v", d)
	}

	blockSeq = 4
	row.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING
	tree.Put(assignedPath, row.Encode())
	d = tc.frame(t, sess, update(projection.Change{Path: assignedPath}))
	if d.Net.Present || d.Live.Present || len(d.Instances) != 1 || d.Instances[0].Instance.State != row.Instance.State {
		t.Fatalf("a change of an assigned instance: %+v", d)
	}
	if st := d.Instances[0].Status; !st.Present || st.Value.Runner.Value.NumberOfRestarts != 3 {
		t.Fatalf("the instance carries the status %+v, want the latest the node holds", st)
	}
	if view := tc.viewOf(); len(view) != 1 || view[0].Instance.State != row.Instance.State {
		t.Fatalf("the view after a change of an instance: %+v", view)
	}

	blockSeq = 5
	tree.Delete(assignedPath)
	d = tc.frame(t, sess, update(projection.Change{Path: assignedPath[:3], Removed: true}))
	if len(d.Instances) != 1 || d.Instances[0].Instance.ID != 70 || d.Instances[0].Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		t.Fatalf("an instance that is no longer assigned: %+v", d.Instances)
	}
	if view := tc.viewOf(); len(view) != 0 {
		t.Fatalf("the view holds %+v after the instance left", view)
	}

	blockSeq = 6
	attempt := apigen.AcmeIssuanceAttempt{Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: nodeID, AnsweringNodes: []uint64{nodeID}, State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED}
	attemptPath := append(slices.Clone(acmePath), projection.AcmeAttempts, 31)
	held := apigen.NodeAcmeAttempt{Attempt: attempt, Version: 4}
	tree.Put(attemptPath, held.Encode())
	d = tc.frame(t, sess, update(projection.Change{Path: attemptPath}))
	if !d.Acme.Present || !d.Acme.Value.Live || d.Net.Present || len(d.Instances) != 0 || d.Live.Present {
		t.Fatalf("a change of an attempt: %+v", d)
	}
	if len(d.Acme.Value.Attempts) != 1 || d.Acme.Value.Attempts[0].Attempt.ID != 31 || d.Acme.Value.Attempts[0].Version != 4 {
		t.Fatalf("the attempts of the frame: %+v", d.Acme.Value.Attempts)
	}

	blockSeq = 7
	setLive(apigen.LiveDeployment{DeploymentID: 9, VolumeID: 5})
	forged := update(projection.Change{Path: livePath})
	forged.Tree.Value.Root[0] ^= 1
	if err := sess.applyProjection(tc.ctx, forged); err == nil {
		t.Fatal("a tree that does not hash to its root was applied")
	}
	tc.rec.none(t)
	for _, bare := range []*apigen.MsgToSecondary{
		{NodeUpdate: apigen.Some(apigen.NodeProjection{BlockSeq: 8})},
		{NodeSnapshot: apigen.Some(apigen.NodeProjection{BlockSeq: 8})},
	} {
		s := tc.newSession()
		s.dispatch(tc.ctx, bare)
		if s.err == nil {
			t.Fatalf("a frame with no tree was accepted: %+v", bare)
		}
	}
	tc.rec.none(t)
}

func TestTheCoreStoresThePrunedTreeItHolds(t *testing.T) {
	const nodeID uint64 = 4
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	tc := newTestCore(t, nodeID, dbPath)
	sess := tc.newSession()
	follow := func(stage string, p *apigen.NodeProjection) {
		t.Helper()
		tc.frame(t, sess, p)
		assertStoredTree(t, tc.store, sess, nodeID, stage)
	}
	if _, ok, err := tc.store.StoredProjectionTree(nodeID); ok || err != nil {
		t.Fatalf("a new store holds a tree: ok=%v err=%v", ok, err)
	}

	f := newTreeFixture(t, nodeID, network.GeneratePrefix())
	f.setLive(8)
	f.assign(testAssignment(70, 8, nodeID))
	follow("snapshot", f.snapshot())
	follow("second instance", f.update(f.assign(testAssignment(71, 8, nodeID))))
	row := testAssignment(70, 8, nodeID)
	row.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING
	follow("changed instance and live", f.update(f.assign(row), f.setLive(8, 9)))
	follow("one instance leaves", f.update(f.unassign(70)))
	follow("the last instance leaves", f.update(f.unassign(71)))
	follow("an instance under a branch that was removed", f.update(f.assign(testAssignment(72, 9, nodeID))))
	follow("a frame under another cluster prefix", f.update(f.setPrefix(network.GeneratePrefix())))

	tc.store.Close()
	tc.store = state.Open(dbPath)
	defer tc.store.Close()
	assertStoredTree(t, tc.store, sess, nodeID, "after the database is opened again")

	sess = tc.newSession()
	f.unassign(72)
	follow("the snapshot of a new session", f.snapshot())
}

// The core reads the network of a frame. A network that does not read is
// reported to the primary by the core, which hands the reconciler the rest
// of the frame and no network.
func TestAFrameWhoseNetworkDoesNotReadIsStoredAndReported(t *testing.T) {
	const nodeID uint64 = 4
	tc := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	defer tc.store.Close()
	sess := tc.newSession()
	f := newTreeFixture(t, nodeID, network.GeneratePrefix())
	f.self.WgPublicKey = "not a key"
	f.setSelf()
	f.setLive(8)
	f.assign(testAssignment(70, 8, nodeID))
	first := f.snapshot()
	d := tc.frame(t, sess, first)
	assertStoredTree(t, tc.store, sess, nodeID, "a first snapshot whose network does not read")
	if d.Net.Present || !d.Snapshot || instanceIDs(d.Instances)[0] != 70 || !d.Live.Present || len(d.Live.Value.Live) != 1 {
		t.Fatalf("the desired state of a snapshot whose network does not read: %+v", d)
	}
	if status := nextNetStatus(t, sess.out); status.PersistedBlockSeq != first.BlockSeq || status.AppliedBlockSeq != 0 || status.ReconciliationError == "" {
		t.Fatalf("the status of a snapshot whose network does not read: %+v", status)
	}

	f.self.WgPublicKey = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
	good := f.update(f.setSelf())
	if d = tc.frame(t, sess, good); !d.Net.Present || d.Net.Value.BlockSeq != good.BlockSeq {
		t.Fatalf("the network of the frame that repairs it: %+v", d.Net)
	}

	f.self.WgListenPort = 0
	bad := f.update(f.setSelf(), f.assign(testAssignment(71, 9, nodeID)), f.setLive(8, 9))
	d = tc.frame(t, sess, bad)
	if d.Net.Present || len(d.Instances) != 1 || d.Instances[0].Instance.ID != 71 || !d.Live.Present || len(d.Live.Value.Live) != 2 {
		t.Fatalf("the desired state of an update whose network does not read: %+v", d)
	}
	if status := nextNetStatus(t, sess.out); status.PersistedBlockSeq != bad.BlockSeq || status.ReconciliationError == "" {
		t.Fatalf("the status of an update whose network does not read: %+v", status)
	}
}

// The reconciler reports the block whose network it applied, and the core
// states it with the block it stored.
func TestTheCoreStatesTheNetworkTheReconcilerApplied(t *testing.T) {
	const nodeID uint64 = 4
	tc := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	defer tc.store.Close()
	sess := tc.newSession()
	f := newTreeFixture(t, nodeID, network.GeneratePrefix())
	tc.frame(t, sess, f.snapshot())
	tc.frame(t, sess, f.update(f.assign(testAssignment(70, 8, nodeID))))

	tc.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{Net: &apigen.NetApplied{BlockSeq: 1}}})
	if got := nextNetStatus(t, sess.out); got.PersistedBlockSeq != 2 || got.AppliedBlockSeq != 1 || got.ReconciliationError != "" {
		t.Fatalf("the status of a network applied: %+v", got)
	}
	tc.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{Net: &apigen.NetApplied{BlockSeq: 2, Err: "the kernel refused"}}})
	if got := nextNetStatus(t, sess.out); got.PersistedBlockSeq != 2 || got.AppliedBlockSeq != 0 || got.ReconciliationError != "the kernel refused" {
		t.Fatalf("the status of a network the kernel refused: %+v", got)
	}
}

// A status the reconciler reports is stored, given the next version, and
// stated by the sender of the session.
func TestAReportedStatusIsStoredAndStated(t *testing.T) {
	const nodeID uint64 = 4
	tc := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	defer tc.store.Close()
	sess := tc.newSession()
	f := newTreeFixture(t, nodeID, network.GeneratePrefix())
	f.assign(testAssignment(70, 8, nodeID))
	tc.frame(t, sess, f.snapshot())

	tc.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{Instance: &apigen.InstanceStatus{InstanceID: 70, Runner: apigen.Some(apigen.RunnerStatus{NumberOfRestarts: 2})}}})
	if view := tc.viewOf(); len(view) != 1 || view[0].Status.Value.Runner.Value.NumberOfRestarts != 2 {
		t.Fatalf("the view after a report: %+v", view)
	}
	sess.statuses.changed(tc.takeStatusesPending())
	var stated []apigen.Mutation
	for len(sess.out.ch) > 0 {
		if msg := <-sess.out.ch; msg.Write.Present {
			stated = append(stated, msg.Write.Value.Write.Mutations...)
		}
	}
	if len(stated) != 1 || stated[0].EntityID() != 70 || stated[0].Header.Version != 1 {
		t.Fatalf("stated %+v, want the status of instance 70 as version 1", stated)
	}
}

// A node whose primary does not answer within the boot timeout starts from
// the tree it stored: the snapshot of it, with no live deployments and no
// order of an attempt. Once a snapshot of the primary was applied, the
// stored tree is not.
func TestANodeStartsFromTheStoredTreeWhenThePrimaryIsAway(t *testing.T) {
	const nodeID uint64 = 4
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	tc := newTestCore(t, nodeID, dbPath)
	tc.applyStored(tc.ctx)
	tc.rec.none(t)

	prefix := network.GeneratePrefix()
	sess := tc.newSession()
	f := newTreeFixture(t, nodeID, prefix)
	f.self.IngressPublish = []apigen.IngressPublish{{Address: "203.0.113.10", Port: 443}}
	f.setSelf()
	tc.frame(t, sess, f.snapshot())
	tc.frame(t, sess, f.update(f.assign(testAssignment(70, 8, nodeID))))
	want, err := sess.follower.Net()
	if err != nil {
		t.Fatal(err)
	}
	tc.applyStored(tc.ctx)
	tc.rec.none(t)
	tc.store.Close()

	restarted := newTestCore(t, nodeID, dbPath)
	defer restarted.store.Close()
	restarted.applyStored(restarted.ctx)
	d := restarted.rec.take(t)
	if !d.Snapshot || !d.Stored || d.BlockSeq != 2 || d.NodeID != nodeID || !bytes.Equal(d.Prefix, prefix.Bytes()) || d.Live.Present {
		t.Fatalf("the desired state of the stored tree: %+v", d)
	}
	if !d.Net.Present || !reflect.DeepEqual(&d.Net.Value, want) {
		t.Fatalf("a restarted node reads %+v from its stored tree, the session held %+v", d.Net, want)
	}
	if ids := instanceIDs(d.Instances); len(ids) != 1 || ids[0] != 70 {
		t.Fatalf("the instances of the stored tree: %v", ids)
	}
	if !d.Acme.Present || d.Acme.Value.Live {
		t.Fatalf("the attempts of the stored tree: %+v, want them held with no session", d.Acme)
	}
}
