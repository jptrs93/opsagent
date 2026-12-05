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

	req, expectedVersion := mustUpsertEnrollmentRequest(t, store, "127.0.0.1", "v1", apigen.NodeReported{Identifier: "new-id", UnderlayAddress: mustAddr("10.0.0.9"), WgPublicKey: ""})
	if _, err := AcceptEnrollmentRequest(store, apigen.UserAuthor(1), req.ID, "primary", req.RequestingMachineID, expectedVersion); !errors.Is(err, laws.ErrDuplicateNodeName) {
		t.Fatalf("accept collision error = %v, want laws.ErrDuplicateNodeName", err)
	}
	if _, err := AcceptEnrollmentRequest(store, apigen.UserAuthor(1), req.ID, "fresh-name", req.RequestingMachineID, expectedVersion); err != nil {
		t.Fatalf("accept after collision: %v", err)
	}
}
