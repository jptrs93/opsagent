package secondary

import (
	"context"
	"path/filepath"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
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

func applySnapshotFrame(ctx context.Context, out *outbox, store *state.Service, items ...apigen.NodeInstance) {
	applyProjectionFrame(ctx, out, store, projectionFrame{instances: items, snapshot: true}, &primarySessionState{statuses: newStatusSender(out, store)}, nil, nil, nil, nil)
}

func instanceIDs(states []apigen.InstanceState) []uint64 {
	out := make([]uint64, 0, len(states))
	for _, s := range states {
		out = append(out, s.Instance.ID)
	}
	slices.Sort(out)
	return out
}

// TestApplySnapshotPrunesInstancesMissingFromSnapshot covers a secondary rejoining
// after the primary has dropped one of its assignments. The snapshot is the
// primary's complete set for this node, so the instance it omits must be torn
// down: no further update naming it will ever arrive.
func TestApplySnapshotPrunesInstancesMissingFromSnapshot(t *testing.T) {
	const nodeID uint64 = 5
	store := state.Open(filepath.Join(t.TempDir(), "secondary.db"))
	defer store.Close()

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 16), ctx: ctx}

	// Two assignments arrive, then the primary reconnects knowing only about 41.
	applySnapshotFrame(ctx, out, store, testAssignment(41, 8, nodeID), testAssignment(42, 9, nodeID))
	if got := instanceIDs(store.FetchScheduledSnapshot(nil)); len(got) != 2 {
		t.Fatalf("instances after first snapshot = %v, want 41 and 42", got)
	}

	applySnapshotFrame(ctx, out, store, testAssignment(41, 8, nodeID))

	got := instanceIDs(store.FetchScheduledSnapshot(nil))
	if len(got) != 1 || got[0] != 41 {
		t.Fatalf("instances after second snapshot = %v, want [41]", got)
	}
}

func TestApplyProjectionStoresRowsAndHoldsAttempts(t *testing.T) {
	const nodeID uint64 = 1
	store := state.Open(filepath.Join(t.TempDir(), "secondary.db"))
	defer store.Close()
	holder := acmenode.NewHolder()

	attempts := []apigen.AcmeIssuanceAttempt{{ID: 5, Hostname: "app.example.test", State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED}}
	frame := projectionFrame{instances: []apigen.NodeInstance{testAssignment(41, 8, nodeID), testAssignment(42, 9, nodeID)}, snapshot: true, acmeChanged: true, acme: attempts}
	if pruned := applyProjection(store, frame, holder); len(pruned) != 0 {
		t.Fatalf("the first snapshot finalized %v", pruned)
	}
	if got := instanceIDs(store.FetchScheduledSnapshot(nil)); len(got) != 2 {
		t.Fatalf("instances after the frame = %v, want 41 and 42", got)
	}
	if held := holder.Get(); !held.Live || len(held.Attempts) != 1 || held.Attempts[0].ID != 5 {
		t.Fatalf("held attempts = %+v, want the attempt of the frame as delivered by a session", held)
	}

	frame = projectionFrame{instances: []apigen.NodeInstance{testAssignment(41, 8, nodeID)}, snapshot: true}
	if pruned := applyProjection(store, frame, holder); len(pruned) != 1 || pruned[0] != 42 {
		t.Fatalf("a snapshot without instance 42 finalized %v", pruned)
	}
	if held := holder.Get(); len(held.Attempts) != 1 {
		t.Fatalf("a frame that changed no attempt replaced the held ones: %+v", held)
	}
	holder.EndSession()
	if held := holder.Get(); held.Live || len(held.Attempts) != 1 {
		t.Fatalf("held attempts after the session ended = %+v, want the same attempts and no session", held)
	}
}

type recordingLiveDeployments struct {
	sets  [][]apigen.LiveDeployment
	kicks int
}

func (r *recordingLiveDeployments) SetLive(live []apigen.LiveDeployment) {
	r.sets = append(r.sets, live)
}
func (r *recordingLiveDeployments) Kick() { r.kicks++ }

func TestProjectionFrameRecordsLiveDeployments(t *testing.T) {
	const nodeID uint64 = 1
	store := state.Open(filepath.Join(t.TempDir(), "secondary.db"))
	defer store.Close()
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 16), ctx: ctx}
	sess := &primarySessionState{statuses: newStatusSender(out, store)}
	live := &recordingLiveDeployments{}
	apply := func(frame projectionFrame) {
		applyProjectionFrame(ctx, out, store, frame, sess, nil, nil, live, nil)
	}

	apply(projectionFrame{blockSeq: 1, instances: []apigen.NodeInstance{testAssignment(41, 8, nodeID)}})
	if len(live.sets) != 0 || live.kicks != 1 {
		t.Fatalf("an update without the section: sets=%v kicks=%d, want no set and one kick", live.sets, live.kicks)
	}

	apply(projectionFrame{blockSeq: 2, deployments: &apigen.NodeDeployments{}})
	if len(live.sets) != 1 || len(live.sets[0]) != 0 {
		t.Fatalf("an update with an empty section: sets=%v, want one empty set", live.sets)
	}

	apply(projectionFrame{
		blockSeq:    3,
		instances:   []apigen.NodeInstance{testAssignment(42, 9, nodeID)},
		deployments: &apigen.NodeDeployments{Live: []apigen.LiveDeployment{{DeploymentID: 8, VolumeID: 8}, {DeploymentID: 9, VolumeID: 5}}},
	})
	if got := instanceIDs(store.FetchScheduledSnapshot(nil)); len(got) != 2 {
		t.Fatalf("instances after a frame with rows and the section = %v, want 41 and 42", got)
	}
	if len(live.sets) != 2 || len(live.sets[1]) != 2 || live.sets[1][0].DeploymentID != 8 || live.sets[1][0].VolumeID != 8 || live.sets[1][1].DeploymentID != 9 || live.sets[1][1].VolumeID != 5 {
		t.Fatalf("a frame with rows dropped its live deployments: sets=%v", live.sets)
	}
	if live.kicks != 2 {
		t.Fatalf("a frame with rows did not kick the sweep: kicks=%d", live.kicks)
	}
}
