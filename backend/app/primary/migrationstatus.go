package primary

import (
	"context"
	"database/sql"
	"encoding/json"
	"net/url"
	"os"
	"path/filepath"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/storage/primarydb2/migrate"
)

type migrationStatus struct {
	Migrated bool   `json:"migrated"`
	TenantID string `json:"tenant_id,omitempty"`
	Cut      int64  `json:"cut"`
	Through  int64  `json:"through"`
	Blocks   uint64 `json:"blocks"`
	// Head is the last block of the write log.
	Head int64 `json:"head"`
}

// MigrationStatus prints how far the storage of the next format reaches
// beside the write log. It reads both and runs beside a running primary.
func MigrationStatus(ctx context.Context) error {
	dataDir := ainit.StaticConfig.DataDir
	source := url.URL{Scheme: "file", Path: filepath.Join(dataDir, "primary.db"), RawQuery: "mode=ro&_pragma=busy_timeout(5000)"}
	db, err := sql.Open("sqlite", source.String())
	if err != nil {
		return err
	}
	defer db.Close()
	var out migrationStatus
	if err := db.QueryRowContext(ctx, "SELECT COALESCE(MAX(block_seq),0) FROM blocks").Scan(&out.Head); err != nil {
		return err
	}
	logPath := filepath.Join(dataDir, migration.Dir, "log.db")
	if out.Migrated, err = migrate.Converted(logPath); err != nil {
		return err
	}
	if out.Migrated {
		p, err := migrate.ReadPosition(logPath)
		if err != nil {
			return err
		}
		out.TenantID, out.Cut, out.Through, out.Blocks = p.TenantID, p.Cut, p.Through, p.Blocks
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetIndent("", "  ")
	return enc.Encode(out)
}
