package core

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

type senderFixture struct {
	t     *testing.T
	store *state.Service
	out   *outbox
	seq   uint64
}

func newSenderFixture(t *testing.T, dbPath string) *senderFixture {
	t.Helper()
	ctx, cancel := context.WithCancel(context.Background())
	store := state.Open(dbPath)
	t.Cleanup(func() {
		cancel()
		store.Close()
	})
	return &senderFixture{t: t, store: store, out: &outbox{ch: make(chan *apigen.MsgToPrimary, 16), ctx: ctx}}
}

func (f *senderFixture) report(id uint64, restarts uint32) {
	st := apigen.InstanceStatus{InstanceID: id, Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING, NumberOfRestarts: restarts})}
	st.BumpUpdatedAt()
	f.store.WriteStatus(st)
}

// sent is the writes in the outbox, each as instance:version:restarts of
// its mutations. seq is the seq of the last.
func (f *senderFixture) sent() [][][3]uint64 {
	f.t.Helper()
	var out [][][3]uint64
	for {
		select {
		case msg := <-f.out.ch:
			w := msg.Write.Value.Write
			if !msg.Write.Present || w.OperationGroupID != apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES {
				f.t.Fatalf("the sender sent %+v", msg)
			}
			f.seq = msg.Write.Value.Seq
			var batch [][3]uint64
			for i := range w.Mutations {
				m := &w.Mutations[i]
				st := m.Entity().Value.InstanceStatus
				if st.InstanceID != m.EntityID() || (m.Kind() == apigen.MutationKind_MUTATION_KIND_CREATE) != (m.Header.Version == 1) {
					f.t.Fatalf("the sender stated the mutation %+v", m.Header)
				}
				batch = append(batch, [3]uint64{st.InstanceID, uint64(m.Header.Version), uint64(st.Runner.Value.NumberOfRestarts)})
			}
			out = append(out, batch)
		default:
			return out
		}
	}
}

// made answers the last write as a write the primary made.
func (f *senderFixture) made(sender *statusSender) {
	f.t.Helper()
	if err := sender.answered(&apigen.NodeWriteReply{Seq: f.seq}); err != nil {
		f.t.Fatal(err)
	}
}

func held(id uint64, version uint32) apigen.NodeInstance {
	row := testAssignment(id, id+100, 5)
	row.StatusVersion = version
	return row
}

func equalBatches(a, b [][][3]uint64) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if len(a[i]) != len(b[i]) {
			return false
		}
		for j := range a[i] {
			if a[i][j] != b[i][j] {
				return false
			}
		}
	}
	return true
}

// A session sends nothing before its first snapshot. The snapshot states the
// version the primary holds of each instance, and the node states every
// status above it as one write. A status written later is stated once.
func TestStatusSenderStatesTheBacklogAboveTheSnapshotAsOneWrite(t *testing.T) {
	f := newSenderFixture(t, filepath.Join(t.TempDir(), "secondary.db"))
	for restarts := uint32(1); restarts <= 4; restarts++ {
		f.report(41, restarts)
	}
	f.report(42, 1)
	f.report(42, 2)
	sender := newStatusSender(f.out, f.store)
	sender.changed([]uint64{41, 42, 43})
	if got := f.sent(); len(got) != 0 {
		t.Fatalf("the sender sent %v before a snapshot", got)
	}
	sender.snapshot([]apigen.NodeInstance{held(41, 2), held(42, 2), held(43, 0)})
	if got, want := f.sent(), [][][3]uint64{{{41, 3, 3}, {41, 4, 4}}}; !equalBatches(got, want) {
		t.Fatalf("after the snapshot the sender sent %v, want %v", got, want)
	}
	f.made(sender)
	f.report(43, 9)
	f.report(41, 5)
	sender.changed([]uint64{43, 41})
	sender.changed([]uint64{43, 41})
	if got, want := f.sent(), [][][3]uint64{{{41, 5, 5}, {43, 1, 9}}}; !equalBatches(got, want) {
		t.Fatalf("after two new statuses the sender sent %v, want %v", got, want)
	}
	f.made(sender)

	again := newStatusSender(f.out, f.store)
	again.snapshot([]apigen.NodeInstance{held(41, 5), held(42, 2), held(43, 1)})
	if got := f.sent(); len(got) != 0 {
		t.Fatalf("a new session whose snapshot states the versions the node has sent %v", got)
	}
	earlier := newStatusSender(f.out, f.store)
	earlier.snapshot([]apigen.NodeInstance{held(41, 3), held(42, 2), held(43, 1)})
	if got, want := f.sent(), [][][3]uint64{{{41, 4, 4}, {41, 5, 5}}}; !equalBatches(got, want) {
		t.Fatalf("after a snapshot that states an earlier version the sender sent %v, want %v", got, want)
	}
}

// A sender states one write at a time. What the node writes while a write
// is unanswered is stated as the next write, once the primary has made the
// last.
func TestStatusSenderStatesTheNextWriteOnceTheLastIsAnswered(t *testing.T) {
	f := newSenderFixture(t, filepath.Join(t.TempDir(), "secondary.db"))
	f.report(41, 1)
	sender := newStatusSender(f.out, f.store)
	sender.snapshot([]apigen.NodeInstance{held(41, 0), held(42, 0)})
	if got, want := f.sent(), [][][3]uint64{{{41, 1, 1}}}; !equalBatches(got, want) {
		t.Fatalf("the sender sent %v, want %v", got, want)
	}
	f.report(41, 2)
	f.report(42, 1)
	f.report(41, 3)
	sender.changed([]uint64{41})
	sender.changed([]uint64{42, 41})
	if got := f.sent(); len(got) != 0 {
		t.Fatalf("the sender stated %v while a write was unanswered", got)
	}
	f.made(sender)
	if got, want := f.sent(), [][][3]uint64{{{41, 2, 2}, {41, 3, 3}, {42, 1, 1}}}; !equalBatches(got, want) {
		t.Fatalf("after the answer the sender sent %v, want %v", got, want)
	}
	f.made(sender)
	if got := f.sent(); len(got) != 0 {
		t.Fatalf("the sender stated %v with nothing to state", got)
	}
	if err := sender.answered(&apigen.NodeWriteReply{Seq: f.seq}); err == nil {
		t.Fatal("an answer to no write was taken")
	}
}

// The primary refuses a write whole for an instance the node does not run
// any more, and names the mutation. The node states the write again without
// the statuses of that instance, and states none of it later in the
// session. Any other refusal ends the session.
func TestStatusSenderLeavesOutAnInstanceThePrimaryRefuses(t *testing.T) {
	f := newSenderFixture(t, filepath.Join(t.TempDir(), "secondary.db"))
	f.report(41, 1)
	f.report(42, 1)
	f.report(42, 2)
	sender := newStatusSender(f.out, f.store)
	sender.snapshot([]apigen.NodeInstance{held(41, 0), held(42, 0)})
	if got, want := f.sent(), [][][3]uint64{{{41, 1, 1}, {42, 1, 1}, {42, 2, 2}}}; !equalBatches(got, want) {
		t.Fatalf("the sender sent %v, want %v", got, want)
	}
	refusal := func(rejection apigen.OperationRejectionValueOneof) *apigen.NodeWriteReply {
		reply := &apigen.NodeWriteReply{Seq: f.seq, Refused: apigen.Some(apigen.OperationError{})}
		reply.Refused.Value.Rejection.Value = rejection
		return reply
	}
	if err := sender.answered(refusal(apigen.OperationRejectionValueOneof{Access: &apigen.AccessRejection{Items: []apigen.AccessRejectionItem{{Mutation: 1}, {Mutation: 2}}}})); err != nil {
		t.Fatal(err)
	}
	if got, want := f.sent(), [][][3]uint64{{{41, 1, 1}}}; !equalBatches(got, want) {
		t.Fatalf("after the refusal the sender sent %v, want %v", got, want)
	}
	f.made(sender)
	f.report(42, 3)
	f.report(41, 2)
	sender.changed([]uint64{42, 41})
	if got, want := f.sent(), [][][3]uint64{{{41, 2, 2}}}; !equalBatches(got, want) {
		t.Fatalf("after the instance was left out the sender sent %v, want %v", got, want)
	}
	if err := sender.answered(refusal(apigen.OperationRejectionValueOneof{Stale: &apigen.Stale{Mutations: []uint32{0}}})); err == nil {
		t.Fatal("a stale refusal did not end the session")
	}
}

// A node whose last status is numbered below the version the primary holds
// has lost the count: its database was replaced, or the primary wrote a
// status of the instance. It reports the status it has as the version after
// the primary's.
func TestStatusSenderAdoptsTheVersionOfThePrimaryWhenItIsBehind(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	f := newSenderFixture(t, dbPath)
	f.report(41, 1)
	f.report(41, 2)
	sender := newStatusSender(f.out, f.store)
	sender.snapshot([]apigen.NodeInstance{held(41, 30), held(42, 7)})
	if got, want := f.sent(), [][][3]uint64{{{41, 31, 2}}}; !equalBatches(got, want) {
		t.Fatalf("a node behind the primary sent %v, want its last status as the version after the primary's: %v", got, want)
	}
	f.made(sender)
	f.report(41, 3)
	f.report(42, 1)
	sender.changed([]uint64{41, 42})
	if got, want := f.sent(), [][][3]uint64{{{41, 32, 3}, {42, 8, 1}}}; !equalBatches(got, want) {
		t.Fatalf("after the node took the primary's version it sent %v, want %v", got, want)
	}
	again := newStatusSender(f.out, f.store)
	again.snapshot([]apigen.NodeInstance{held(41, 32), held(42, 8)})
	if got := f.sent(); len(got) != 0 {
		t.Fatalf("the next session sent %v, want nothing", got)
	}

	f.store.Close()
	reopened := state.Open(dbPath)
	defer reopened.Close()
	if got := reopened.StatusesAbove(41, 30); len(got) != 2 || got[0].Version != 31 || got[1].Version != 32 {
		t.Fatalf("after a restart the node holds %+v above version 30, want versions 31 and 32", got)
	}
}
