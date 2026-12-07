package state

import (
	"bytes"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func runningStatus(instanceID uint64) apigen.InstanceStatus {
	return apigen.InstanceStatus{
		InstanceID: instanceID,
		UpdatedAt:  apigen.Some(time.UnixMilli(1_700_000_000_000)),
		Preparer:   apigen.Some(apigen.PreparerStatus{Artifact: "art", Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY)}),
		Runner: apigen.Some(apigen.RunnerStatus{
			RunningPid:         apigen.Some(uint32(4242)),
			RunningArtifact:    "art",
			Status:             apigen.RunningStatus_RUNNING_STATUS_CRASHED,
			NumberOfRestarts:   3,
			LastRestartAt:      apigen.Some(time.UnixMilli(1_700_000_000_000)),
			NetworkDiagnostics: []string{"listener is IPv4-only"},
			ExitCode:           apigen.Some(int32(2)),
			CrashReason:        apigen.CrashReason_CRASH_REASON_START_FAILED,
		}),
	}
}

// A node sends a status from the row it stored, and gives the reconciler
// the latest one after a restart, so the row holds every field of the
// status.
func TestAStoredStatusIsTheStatusThatWasWritten(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	store := Open(dbPath)
	written := runningStatus(11)
	store.WriteStatus(written)
	stored := store.StatusesAbove(11, 0)
	if len(stored) != 1 || stored[0].Version != 1 {
		t.Fatalf("the store holds %+v, want the status as version 1", stored)
	}
	if got, want := stored[0].Status.Encode(), written.Encode(); !bytes.Equal(got, want) {
		t.Fatalf("the stored status is %+v, the status written is %+v", stored[0].Status, written)
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}

	store = Open(dbPath)
	defer store.Close()
	latest, ok := store.LatestStatus(11)
	if !ok || !bytes.Equal(latest.Encode(), written.Encode()) {
		t.Fatalf("the latest status after a restart is %+v, %v, want the status written", latest, ok)
	}
	next := written
	next.Runner.Value.NumberOfRestarts = 4
	store.WriteStatus(next)
	if got := store.StatusesAbove(11, 1); len(got) != 1 || got[0].Version != 2 {
		t.Fatalf("the next status after a restart = %+v, want version 2", got)
	}
	if latest, _ := store.LatestStatus(11); latest.Runner.Value.NumberOfRestarts != 4 {
		t.Fatalf("the latest status = %+v, want the one written last", latest)
	}
}

func TestTheNodeIDIsStoredOnce(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	store := Open(dbPath)
	if id, ok := store.NodeID(); ok {
		t.Fatalf("a new database holds node id %d", id)
	}
	store.SetNodeID(23)
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}
	store = Open(dbPath)
	defer store.Close()
	if id, ok := store.NodeID(); !ok || id != 23 {
		t.Fatalf("the node id = %d, %v, want 23", id, ok)
	}
}

// A node that lost the count of the statuses of an instance reports its last
// status as the version after the one the primary holds.
func TestAdoptStatusVersionRenumbersAStatusBehindThePrimary(t *testing.T) {
	store := Open(filepath.Join(t.TempDir(), "secondary.db"))
	defer store.Close()
	store.WriteStatus(runningStatus(11))
	store.AdoptStatusVersion(11, 5)
	if got := store.StatusesAbove(11, 5); len(got) != 1 || got[0].Version != 6 {
		t.Fatalf("the statuses above the primary's version = %+v, want the last as version 6", got)
	}
	store.AdoptStatusVersion(12, 3)
	store.WriteStatus(apigen.InstanceStatus{InstanceID: 12})
	if got := store.StatusesAbove(12, 3); len(got) != 1 || got[0].Version != 4 {
		t.Fatalf("the first status of an instance the primary holds at 3 = %+v, want version 4", got)
	}
}
