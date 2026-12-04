package state

import (
	"path/filepath"
	"testing"
)

// The time of the last block and the head of each stream are the same after
// a restart, where they are read from the log.
func TestLastBlockTimeAndHeadsSurviveRestart(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := openForTest(dbPath)
	seedDeployment(t, store, "app")
	var seq, at int64
	var core, reported uint64
	store.View(func() {
		seq, at = store.LastBlockSeq(), store.LastBlockTime()
		core, reported = store.Heads()
	})
	if seq == 0 || at == 0 || core == 0 {
		t.Fatalf("after a write the engine is at block %d, time %d and event %d of core", seq, at, core)
	}
	if err := store.Close(); err != nil {
		t.Fatalf("close: %v", err)
	}

	store = openForTest(dbPath)
	t.Cleanup(func() { _ = store.Close() })
	store.View(func() {
		gotCore, gotReported := store.Heads()
		if store.LastBlockSeq() != seq || store.LastBlockTime() != at || gotCore != core || gotReported != reported {
			t.Fatalf("after a restart the engine is at block %d, time %d and events %d and %d, want %d, %d, %d and %d",
				store.LastBlockSeq(), store.LastBlockTime(), gotCore, gotReported, seq, at, core, reported)
		}
	})
}
