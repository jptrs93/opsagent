package primary

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primarybootstrap"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func FoundingMaterial(_ context.Context) error {
	dataDir := ainit.StaticConfig.DataDir
	machineID, err := primarybootstrap.MachineID(dataDir)
	if err != nil {
		return err
	}
	store := state.Open(filepath.Join(dataDir, "primary.db"), machineID)
	defer store.Close()
	public, held := migration.PublicFounding(store.Queries())
	if !held {
		return errors.New("the cluster holds no founding material: rotate the root key, or prepare the migration under Settings")
	}
	out := json.NewEncoder(os.Stdout)
	out.SetIndent("", "  ")
	return out.Encode(public)
}
