package nodes

import (
	"errors"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestNodeNameUniquenessEnforcedInGo(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ensureNode(store, "primary", "primary", testUnderlay, "")
	ensureNode(store, "worker", "worker-id", testUnderlay, "")

	if _, _, err := statetest.RequestEnrollment(store, workerReported("worker", "10.0.0.8")); brokenLaw(err) != apigen.LawNodeNodeName {
		t.Fatalf("a request whose identifier is the name of a node = %v, want the law of the node name", err)
	}
	id, _ := requestEnrollment(t, store, workerReported("new-id", "10.0.0.9"))
	if _, err := statetest.AcceptEnrollment(store, store.Self(), id, "primary"); !errors.Is(err, laws.ErrDuplicateNodeName) || brokenLaw(err) != apigen.LawNodeNodeName {
		t.Fatalf("accept collision error = %v, want the law of the node name", err)
	}
	accept(t, store, id, "new-id")
	other, _ := requestEnrollment(t, store, workerReported("other-id", "10.0.0.10"))
	accept(t, store, other, "fresh-name")
}
