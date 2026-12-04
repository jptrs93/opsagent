package secondary

import (
	"context"
	"errors"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/netmapstate"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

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

func setTestNetworkPrefix(t *testing.T, prefix network.Prefix) {
	t.Helper()
	oldDefault := network.Default
	network.SetDefault(network.New(prefix, 0))
	t.Cleanup(func() { network.SetDefault(oldDefault) })
}

func followFixture(t *testing.T, follower *projection.Follower, p *apigen.NodeProjection) projectionFrame {
	t.Helper()
	frame, err := followFrame(follower, p)
	if err != nil {
		t.Fatal(err)
	}
	return frame
}

func TestApplyNetReportsWhatItStoredAndWhatItApplied(t *testing.T) {
	const nodeID uint64 = 4
	ctx := context.Background()
	prefix := network.GeneratePrefix()
	setTestNetworkPrefix(t, prefix)
	f := newTreeFixture(t, nodeID, prefix)
	follower := projection.NewFollower(nodeID)
	holder := netmapstate.NewHolder()
	var applied []network.Remote
	apply := func(remote network.Remote) error {
		applied = append(applied, remote)
		return nil
	}

	frame := followFixture(t, follower, f.snapshot())
	if !frame.netChanged {
		t.Fatal("a snapshot did not report the network as changed")
	}
	status := applyNet(ctx, follower, frame.blockSeq, holder, apply)
	if status.PersistedBlockSeq != 1 || status.AppliedBlockSeq != 1 || status.ReconciliationError != "" {
		t.Fatalf("status of a network that was programmed = %+v", status)
	}
	first := holder.Get()
	if first == nil || first.BlockSeq != 1 || first.Prefix != prefix || first.Remote.Topology.LocalNodeID != int32(nodeID) {
		t.Fatalf("the network held after the snapshot = %+v", first)
	}
	if len(applied) != 1 || !reflect.DeepEqual(applied[0], first.Remote) {
		t.Fatalf("programmed %+v, the node holds %+v", applied, first.Remote)
	}

	f.self.WgListenPort = 51900
	frame = followFixture(t, follower, f.update(f.setSelf()))
	status = applyNet(ctx, follower, frame.blockSeq, holder, func(network.Remote) error { return errors.New("the kernel refused") })
	if status.PersistedBlockSeq != 2 || status.AppliedBlockSeq != 0 || status.ReconciliationError != "the kernel refused" {
		t.Fatalf("status of a network the kernel refused = %+v", status)
	}
	second := holder.Get()
	if second == nil || second.BlockSeq != 2 || second.Remote.Topology.LocalWGPort != 51900 {
		t.Fatalf("the network held after a failed programming = %+v, want the one read at block 2", second)
	}

	f.self.WgPublicKey = "not a key"
	frame = followFixture(t, follower, f.update(f.setSelf()))
	status = applyNet(ctx, follower, frame.blockSeq, holder, apply)
	if status.PersistedBlockSeq != 3 || status.AppliedBlockSeq != 0 || status.ReconciliationError == "" {
		t.Fatalf("status of a network that does not read = %+v", status)
	}
	if holder.Get() != second || len(applied) != 1 {
		t.Fatalf("a network that does not read was held or programmed: held=%+v programmed=%d", holder.Get(), len(applied))
	}

	f.self.WgPublicKey = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
	frame = followFixture(t, follower, f.update(f.setSelf(), f.setPrefix(network.GeneratePrefix())))
	status = applyNet(ctx, follower, frame.blockSeq, holder, apply)
	if status.PersistedBlockSeq != 4 || status.AppliedBlockSeq != 0 || status.ReconciliationError == "" {
		t.Fatalf("status of a network under another cluster prefix = %+v", status)
	}
	if holder.Get() != second || len(applied) != 1 {
		t.Fatalf("a network under another cluster prefix was held or programmed: held=%+v programmed=%d", holder.Get(), len(applied))
	}

	frame = followFixture(t, follower, f.update(f.setPrefix(prefix)))
	status = applyNet(ctx, follower, frame.blockSeq, holder, apply)
	if status.PersistedBlockSeq != 5 || status.AppliedBlockSeq != 5 || status.ReconciliationError != "" {
		t.Fatalf("status of the network that follows = %+v", status)
	}
	if held := holder.Get(); held == nil || held.BlockSeq != 5 || len(applied) != 2 {
		t.Fatalf("the network that follows: held=%+v programmed=%d", held, len(applied))
	}
}

func TestAFrameWhoseNetworkDoesNotReadIsStoredAndReported(t *testing.T) {
	const nodeID uint64 = 4
	store := state.Open(filepath.Join(t.TempDir(), "secondary.db"))
	defer store.Close()
	prefix := network.GeneratePrefix()
	setTestNetworkPrefix(t, prefix)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 64), ctx: ctx}
	sess := &primarySessionState{statuses: newStatusSender(out, store)}
	netMaps := netmapstate.NewHolder()
	live := &recordingLiveDeployments{}
	dispatch := func(snapshot bool, p *apigen.NodeProjection) {
		t.Helper()
		msg := &apigen.MsgToSecondary{NodeUpdate: apigen.Some(*p)}
		if snapshot {
			msg = &apigen.MsgToSecondary{NodeSnapshot: apigen.Some(*p)}
		}
		dispatchFromPrimary(ctx, out, store, newLogStreamTracker(), sess, msg, nodeID, nil, netMaps, live, nil)
		if sess.treeErr != nil {
			t.Fatal(sess.treeErr)
		}
	}

	f := newTreeFixture(t, nodeID, prefix)
	f.self.WgPublicKey = "not a key"
	f.setSelf()
	f.setLive(8)
	f.assign(testAssignment(70, 8, nodeID))
	first := f.snapshot()
	dispatch(true, first)
	assertStoredTree(t, store, sess, nodeID, "a first snapshot whose network does not read")
	if ids := instanceIDs(store.FetchScheduledSnapshot(nil)); len(ids) != 1 || ids[0] != 70 {
		t.Fatalf("instances after a first snapshot whose network does not read = %v, want [70]", ids)
	}
	status := nextNetStatus(t, out)
	if status.PersistedBlockSeq != first.BlockSeq || status.AppliedBlockSeq != 0 || status.ReconciliationError == "" {
		t.Fatalf("status of a first snapshot whose network does not read = %+v", status)
	}
	if netMaps.Get() != nil {
		t.Fatalf("a network that does not read is held: %+v", netMaps.Get())
	}
	if len(live.sets) != 1 || len(live.sets[0]) != 1 || live.sets[0][0].DeploymentID != 8 || live.kicks != 1 {
		t.Fatalf("live deployments of a snapshot whose network does not read: sets=%v kicks=%d", live.sets, live.kicks)
	}

	f.self.WgPublicKey = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
	good := f.update(f.setSelf())
	dispatch(false, good)
	if status := nextNetStatus(t, out); status.PersistedBlockSeq != good.BlockSeq {
		t.Fatalf("status of the frame that repairs the network = %+v, want it stored at %d", status, good.BlockSeq)
	}
	held := netMaps.Get()
	if held == nil || held.BlockSeq != good.BlockSeq {
		t.Fatalf("the network held after the repair = %+v, want the one read at block %d", held, good.BlockSeq)
	}

	f.self.WgListenPort = 0
	bad := f.update(f.setSelf(), f.assign(testAssignment(71, 9, nodeID)), f.setLive(8, 9))
	dispatch(false, bad)
	assertStoredTree(t, store, sess, nodeID, "an update whose network does not read")
	if ids := instanceIDs(store.FetchScheduledSnapshot(nil)); len(ids) != 2 || ids[0] != 70 || ids[1] != 71 {
		t.Fatalf("instances after an update whose network does not read = %v, want [70 71]", ids)
	}
	status = nextNetStatus(t, out)
	if status.PersistedBlockSeq != bad.BlockSeq || status.AppliedBlockSeq != 0 || status.ReconciliationError == "" {
		t.Fatalf("status of an update whose network does not read = %+v", status)
	}
	if netMaps.Get() != held {
		t.Fatalf("a network that does not read replaced the one the node holds: %+v", netMaps.Get())
	}
	if len(live.sets) != 2 || len(live.sets[1]) != 2 || live.kicks != 2 {
		t.Fatalf("live deployments of an update whose network does not read: sets=%v kicks=%d", live.sets, live.kicks)
	}
}

func TestANodeStartsItsNetworkFromTheStoredTree(t *testing.T) {
	const nodeID uint64 = 4
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	store := state.Open(dbPath)
	defer func() { store.Close() }()
	prefix := network.GeneratePrefix()
	setTestNetworkPrefix(t, prefix)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	empty := netmapstate.NewHolder()
	applyStoredProjection(ctx, store, nodeID, empty, acmenode.NewHolder())
	if empty.Get() != nil {
		t.Fatalf("a node that stored no tree started with a network: %+v", empty.Get())
	}

	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 64), ctx: ctx}
	sess := &primarySessionState{statuses: newStatusSender(out, store)}
	session := netmapstate.NewHolder()
	f := newTreeFixture(t, nodeID, prefix)
	f.self.IngressPublish = []apigen.IngressPublish{{Address: "203.0.113.10", Port: 443}}
	f.setSelf()
	for i, p := range []*apigen.NodeProjection{f.snapshot(), f.update(f.assign(testAssignment(70, 8, nodeID)))} {
		msg := &apigen.MsgToSecondary{NodeUpdate: apigen.Some(*p)}
		if i == 0 {
			msg = &apigen.MsgToSecondary{NodeSnapshot: apigen.Some(*p)}
		}
		dispatchFromPrimary(ctx, out, store, newLogStreamTracker(), sess, msg, nodeID, nil, session, nil, nil)
		if sess.treeErr != nil {
			t.Fatal(sess.treeErr)
		}
	}
	want, err := sess.follower.Net()
	if err != nil {
		t.Fatal(err)
	}
	if want.BlockSeq != 2 || len(want.Remote.Publish) != 1 {
		t.Fatalf("the network the session holds = %+v", want)
	}

	store.Close()
	store = state.Open(dbPath)
	started := netmapstate.NewHolder()
	applyStoredProjection(ctx, store, nodeID, started, acmenode.NewHolder())
	if got := started.Get(); !reflect.DeepEqual(got, want) {
		t.Fatalf("a restarted node reads %+v from its stored tree, the session held %+v", got, want)
	}
}

func TestStoredClusterPrefix(t *testing.T) {
	const nodeID uint64 = 4
	prefix := network.GeneratePrefix()

	t.Run("nothing stored", func(t *testing.T) {
		store := state.Open(filepath.Join(t.TempDir(), "secondary.db"))
		defer store.Close()
		if got, err := storedClusterPrefix(store, nodeID); err == nil {
			t.Fatalf("a node that stored nothing has prefix %v", got)
		}
	})

	t.Run("a stored tree", func(t *testing.T) {
		store := state.Open(filepath.Join(t.TempDir(), "secondary.db"))
		defer store.Close()
		f := newTreeFixture(t, nodeID, prefix)
		applyProjection(store, followFixture(t, projection.NewFollower(nodeID), f.snapshot()), nil)
		got, err := storedClusterPrefix(store, nodeID)
		if err != nil || got != prefix {
			t.Fatalf("prefix %v err=%v, want the one of the stored tree %v", got, err, prefix)
		}
	})
}
