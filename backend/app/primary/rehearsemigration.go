package primary

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"time"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primarybootstrap"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb2/migrate"
)

type rehearsal struct {
	Stage    string         `json:"stage"`
	Reason   string         `json:"reason,omitempty"`
	TenantID string         `json:"tenant_id,omitempty"`
	Cut      int64          `json:"cut"`
	Blocks   uint64         `json:"blocks"`
	Seconds  float64        `json:"seconds"`
	Report   any            `json:"report,omitempty"`
	Secrets  map[string]int `json:"secrets,omitempty"`
	// Shared is the hostnames the next format publishes for one of the
	// deployments that claim them.
	Shared []migrate.Shared `json:"shared_hostnames,omitempty"`
}

// RehearseMigration migrates a snapshot of the write log into a temporary
// directory with the keys of this host, checks the result and removes it.
// It changes nothing of the cluster and runs beside a running primary.
func RehearseMigration(ctx context.Context) error {
	dataDir := ainit.StaticConfig.DataDir
	machineID, err := primarybootstrap.MachineID(dataDir)
	if err != nil {
		return err
	}
	work, err := os.MkdirTemp(dataDir, ".rehearsal-*")
	if err != nil {
		return err
	}
	defer os.RemoveAll(work)
	source := url.URL{Scheme: "file", Path: filepath.Join(dataDir, "primary.db"), RawQuery: "mode=ro&_pragma=busy_timeout(5000)"}
	live, err := sql.Open("sqlite", source.String())
	if err != nil {
		return err
	}
	_, err = live.ExecContext(ctx, "VACUUM INTO ?", filepath.Join(work, "primary.db"))
	live.Close()
	if err != nil {
		return fmt.Errorf("taking a snapshot of the write log: %w", err)
	}
	store := state.Open(filepath.Join(work, "primary.db"), machineID)
	defer store.Close()
	mgr, err := secrets.Open(dataDir, store)
	if err != nil {
		return err
	}
	cfg, err := systemconfig.NewService(store)
	if err != nil {
		return err
	}
	start := time.Now()
	storage := migration.Start(ctx, work, store, mgr, cfg)
	defer storage.Close()
	p := storage.Progress()
	out := rehearsal{
		Stage: []string{"not ready", "locked", "failed", "following"}[p.Stage], Reason: p.Reason,
		TenantID: p.TenantID, Cut: p.Cut, Blocks: p.Blocks, Seconds: time.Since(start).Seconds(),
	}
	if p.Stage == migration.Following {
		out.Report = storage.Report()
		out.Shared = storage.Shared()
		if out.Secrets, err = storage.VerifySecrets(ctx); err != nil {
			return fmt.Errorf("the migrated secrets do not open to the values the cluster holds: %w", err)
		}
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetIndent("", "  ")
	if err := enc.Encode(out); err != nil {
		return err
	}
	if p.Stage != migration.Following {
		return errors.New("the history did not migrate")
	}
	return nil
}
