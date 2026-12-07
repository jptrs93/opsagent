package state

import (
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// The head of the log is the same after a restart, where it is read from the
// last block on disk.
func TestTheHeadOfTheLogSurvivesARestart(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := openForTest(dbPath)
	seedDeployment(t, store, "app")
	var before Head
	store.View(func() { before = store.Head() })
	if b := before.Block; b.BlockSeq == 0 || b.Time == 0 || b.Epoch != pq.Epoch || b.Seal.Core.WriteSeq == 0 || before.LogBytes == 0 {
		t.Fatalf("after a write the head of the log is %+v", before)
	}
	if err := store.Close(); err != nil {
		t.Fatalf("close: %v", err)
	}

	store = openForTest(dbPath)
	t.Cleanup(func() { _ = store.Close() })
	store.View(func() {
		if after := store.Head(); !reflect.DeepEqual(after, before) {
			t.Fatalf("after a restart the head of the log is %+v, want %+v", after, before)
		}
	})
}
