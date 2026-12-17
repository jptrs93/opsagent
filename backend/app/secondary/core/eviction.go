package core

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/founding"
	"github.com/jptrs93/opsagent/backend/lib/machinekey"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

var errEvicted = errors.New("this node was evicted from the cluster")

const EvictedMarkerName = "evicted"

func EvictedMarkerExists(dataDir string) bool {
	_, err := os.Stat(filepath.Join(dataDir, EvictedMarkerName))
	return err == nil
}

// evict marks the node as evicted, has the reconciler stop every workload
// and wipe the machine, and removes what the core holds: the database, the
// machine key, the signing key and the cluster certificate.
func (c *Core) evict(ctx context.Context) {
	ctx = logu.AddTag(ctx, "Eviction")
	slog.ErrorContext(ctx, "this node was evicted from the cluster; stopping workloads and wiping cached cluster data")
	marker := filepath.Join(c.cfg.DataDir, EvictedMarkerName)
	if err := os.WriteFile(marker, []byte(time.Now().UTC().Format(time.RFC3339)+"\n"), 0o600); err != nil {
		slog.ErrorContext(ctx, "writing the eviction marker failed", "err", err)
	}
	c.reconciler.Apply(apigen.DesiredState{Evicted: true})
	caPath, certPath, keyPath := certu.SecondaryTLSPaths(ainit.StaticConfig.TLSDir)
	db := filepath.Join(c.cfg.DataDir, DBName)
	for _, path := range []string{
		db, db + "-wal", db + "-shm",
		filepath.Join(c.cfg.DataDir, machinekey.FileName),
		filepath.Join(c.cfg.DataDir, founding.NodeKeyPath),
		caPath, certPath, keyPath,
		c.cfg.ClusterCertPath, c.cfg.ClusterKeyPath,
	} {
		if path == "" {
			continue
		}
		if err := os.Remove(path); err != nil && !os.IsNotExist(err) {
			slog.WarnContext(ctx, fmt.Sprintf("removing %s during eviction failed", path), "err", err)
		}
	}
	slog.ErrorContext(ctx, "eviction finished; this node will not rejoin the cluster; reinstall the secondary to enroll a new identity")
}
