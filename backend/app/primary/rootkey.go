package primary

import (
	"context"
	"fmt"
	"path/filepath"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primarybootstrap"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// NewRootKey replaces the root key of the cluster and prints the new one. It
// is the way to a root key when no admin can sign in to rotate it, and it
// needs the machine key of this host. It runs while the primary is stopped.
func NewRootKey(_ context.Context) error {
	dataDir := ainit.StaticConfig.DataDir
	machineID, err := primarybootstrap.MachineID(dataDir)
	if err != nil {
		return err
	}
	store := state.Open(filepath.Join(dataDir, "primary.db"), machineID)
	defer store.Close()
	mgr, err := secrets.Open(dataDir, store)
	if err != nil {
		return err
	}
	rootKey, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		return fmt.Errorf("making a root key: %w", err)
	}
	if err := migration.Discard(dataDir); err != nil {
		return fmt.Errorf("dropping the migrated history, which the next start makes again under the new root key: %w", err)
	}
	fmt.Printf("Root key: %s\n", rootKey)
	fmt.Print("It is shown once. It replaces the root key the cluster had. Rotate it under Settings after signing in.\n")
	return nil
}
