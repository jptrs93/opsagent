package secondary

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

type senderFixture struct {
	t     *testing.T
	store *state.Service
	out   *outbox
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

func (f *senderFixture) assign(ids ...uint64) {
	items := make([]apigen.InstanceState, len(ids))
	for i, id := range ids {
		row := testAssignment(id, id+100, 5)
		items[i] = apigen.InstanceState{Instance: row.Instance, Config: row.Config}
	}
	f.store.MustApplyAssignments(items, nil, nil, nil)
}

func (f *senderFixture) report(id uint64, restarts uint32) {
	f.store.MustWriteInstanceStatus(id, func(st *apigen.InstanceStatus) bool {
		st.BumpUpdatedAt()
		st.Runner = apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING, NumberOfRestarts: restarts})
		return true
	})
}

// sent is the batches in the outbox, each as instance:version:restarts.
func (f *senderFixture) sent() [][][3]uint64 {
	f.t.Helper()
	var out [][][3]uint64
	for {
		select {
		case msg := <-f.out.ch:
			if !msg.StatusBatch.Present {
				f.t.Fatalf("the sender sent %+v", msg)
			}
			var batch [][3]uint64
			for _, r := range msg.StatusBatch.Value.Statuses {
				batch = append(batch, [3]uint64{r.Status.InstanceID, uint64(r.Version), uint64(r.Status.Runner.Value.NumberOfRestarts)})
			}
			out = append(out, batch)
		default:
			return out
		}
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
// version the primary holds of each instance, and the node sends every
// status above it as one batch. A status written later is sent once.
func TestStatusSenderSendsTheBacklogAboveTheSnapshotAsOneBatch(t *testing.T) {
	f := newSenderFixture(t, filepath.Join(t.TempDir(), "secondary.db"))
	f.assign(41, 42, 43)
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
	f.report(43, 9)
	f.report(41, 5)
	sender.changed([]uint64{43, 41})
	sender.changed([]uint64{43, 41})
	if got, want := f.sent(), [][][3]uint64{{{43, 1, 9}, {41, 5, 5}}}; !equalBatches(got, want) {
		t.Fatalf("after two new statuses the sender sent %v, want %v", got, want)
	}

	again := newStatusSender(f.out, f.store)
	again.snapshot([]apigen.NodeInstance{held(41, 5), held(42, 2), held(43, 1)})
	if got := f.sent(); len(got) != 0 {
		t.Fatalf("a new session whose snapshot states the versions the node has sent %v", got)
	}
	again.snapshot([]apigen.NodeInstance{held(41, 3), held(42, 2), held(43, 1)})
	if got, want := f.sent(), [][][3]uint64{{{41, 4, 4}, {41, 5, 5}}}; !equalBatches(got, want) {
		t.Fatalf("after a snapshot that states an earlier version the sender sent %v, want %v", got, want)
	}
}

// A node whose last status is numbered below the version the primary holds
// has lost the count: its database was replaced, or the primary wrote a
// status of the instance. It reports the status it has as the version after
// the primary's.
func TestStatusSenderAdoptsTheVersionOfThePrimaryWhenItIsBehind(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	f := newSenderFixture(t, dbPath)
	f.assign(41, 42)
	f.report(41, 1)
	f.report(41, 2)
	sender := newStatusSender(f.out, f.store)
	sender.snapshot([]apigen.NodeInstance{held(41, 30), held(42, 7)})
	if got, want := f.sent(), [][][3]uint64{{{41, 31, 2}}}; !equalBatches(got, want) {
		t.Fatalf("a node behind the primary sent %v, want its last status as the version after the primary's: %v", got, want)
	}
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

// The last status a release before format 4 wrote has no number. The node
// reports it as the version after the one the primary holds, which is
// version 1 when the primary holds none.
func TestStatusSenderNumbersAStatusThatHasNoNumber(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	state.Open(dbPath).Close()
	db := sqlitedb.MustOpen(dbPath)
	if _, err := db.Exec(`INSERT INTO scheduled_instance_status (scheduled_instance_id, version, updated_at, runner_status, runner_num_restarts) VALUES (41, 0, 500, 2, 6), (42, 0, 600, 2, 8)`); err != nil {
		t.Fatal(err)
	}
	db.Close()
	f := newSenderFixture(t, dbPath)
	f.assign(41, 42)
	sender := newStatusSender(f.out, f.store)
	sender.snapshot([]apigen.NodeInstance{held(41, 12), held(42, 0)})
	if got, want := f.sent(), [][][3]uint64{{{41, 13, 6}, {42, 1, 8}}}; !equalBatches(got, want) {
		t.Fatalf("a node with statuses that have no number sent %v, want %v", got, want)
	}
	f.report(41, 7)
	sender.changed([]uint64{41})
	if got, want := f.sent(), [][][3]uint64{{{41, 14, 7}}}; !equalBatches(got, want) {
		t.Fatalf("the status after it was sent as %v, want %v", got, want)
	}
}
