package sq

import (
	"database/sql"
	"errors"
	"fmt"
	"strconv"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
)

const DataModelFormatVersion = 5

const formatVersionKey = "format_version"

const formatRefusal = "this database was last started by a release before v0.0.641: start this node on v0.0.641 once before upgrading"

// requireDataModelFormat refuses a database this release cannot read, and
// returns the format of the one it can: 0 for a database with no table.
func requireDataModelFormat(db *sql.DB) int {
	var tables int64
	if err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'`).Scan(&tables); err != nil {
		panic(fmt.Errorf("format check: %w", err))
	}
	if tables == 0 {
		return 0
	}
	var present int64
	if err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'local_kv'`).Scan(&present); err != nil {
		panic(fmt.Errorf("format check: %w", err))
	}
	if present == 0 {
		panic(formatRefusal)
	}
	var raw []byte
	switch err := db.QueryRow(`SELECT value FROM local_kv WHERE key = ?`, formatVersionKey).Scan(&raw); {
	case errors.Is(err, sql.ErrNoRows):
		panic(formatRefusal)
	case err != nil:
		panic(fmt.Errorf("format check: %w", err))
	}
	version, err := strconv.Atoi(string(raw))
	if err != nil {
		panic(fmt.Errorf("format check: local_kv %s = %q", formatVersionKey, raw))
	}
	if version < 4 {
		panic(formatRefusal)
	}
	if version > DataModelFormatVersion {
		panic(fmt.Sprintf("this database was written by a newer release (format %d, this binary reads %d)", version, DataModelFormatVersion))
	}
	return version
}

// convertFormat4 takes the database of a node that a release up to v0.0.643
// started to format 5. The node id goes to local_kv, read from the cached
// instances, which all belong to the node, and the cache of instances is
// dropped: the core holds the projection tree, and the reconciler takes its
// instances from the core. A cache with no instance stores no node id. The
// statuses of the instances of the system deployments, which are the cached
// instances in space 0, are deleted: the primary of this release holds no
// such instance and gives the id of one again. The stored projection is
// deleted, as its tree holds those instances and no leaf of the node: the
// node starts nothing until its first session. A later release removes this
// step.
func convertFormat4(db *sql.DB) {
	tx, err := db.Begin()
	if err != nil {
		panic(fmt.Errorf("format 5: %w", err))
	}
	defer tx.Rollback()
	rows, err := tx.Query(`SELECT blob FROM local_scheduled_instance_cache`)
	if err != nil {
		panic(fmt.Errorf("format 5: reading the cached instances: %w", err))
	}
	var nodeID uint64
	var system []uint64
	for rows.Next() {
		var blob []byte
		if err := rows.Scan(&blob); err != nil {
			panic(fmt.Errorf("format 5: reading the cached instances: %w", err))
		}
		state, err := apigen.DecodeInstanceState(blob)
		if err != nil {
			panic(fmt.Errorf("format 5: decoding a cached instance: %w", err))
		}
		if state.Config.Deployment.SpaceID == 0 {
			system = append(system, state.Instance.ID)
		}
		if state.Instance.NodeID == 0 {
			continue
		}
		if nodeID != 0 && nodeID != state.Instance.NodeID {
			panic(fmt.Sprintf("format 5: the cached instances name nodes %d and %d", nodeID, state.Instance.NodeID))
		}
		nodeID = state.Instance.NodeID
	}
	if err := rows.Err(); err != nil {
		panic(fmt.Errorf("format 5: reading the cached instances: %w", err))
	}
	rows.Close()
	if nodeID != 0 {
		if _, err := tx.Exec(`INSERT INTO local_kv (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value`,
			storage.LocalKVNodeID, []byte(strconv.FormatUint(nodeID, 10))); err != nil {
			panic(fmt.Errorf("format 5: storing the node id: %w", err))
		}
	}
	for _, id := range system {
		if _, err := tx.Exec(`DELETE FROM scheduled_instance_status WHERE scheduled_instance_id = ?`, id); err != nil {
			panic(fmt.Errorf("format 5: deleting the statuses of system instance %d: %w", id, err))
		}
	}
	if _, err := tx.Exec(`DELETE FROM projection_tree`); err != nil {
		panic(fmt.Errorf("format 5: deleting the stored projection: %w", err))
	}
	if _, err := tx.Exec(`DELETE FROM local_kv WHERE key = ?`, storage.LocalKVProjectionTreeSpine); err != nil {
		panic(fmt.Errorf("format 5: deleting the stored projection: %w", err))
	}
	if _, err := tx.Exec(`DROP TABLE local_scheduled_instance_cache`); err != nil {
		panic(fmt.Errorf("format 5: dropping the cached instances: %w", err))
	}
	if _, err := tx.Exec(`UPDATE local_kv SET value = ? WHERE key = ?`, []byte(strconv.Itoa(DataModelFormatVersion)), formatVersionKey); err != nil {
		panic(fmt.Errorf("format 5: %w", err))
	}
	if err := tx.Commit(); err != nil {
		panic(fmt.Errorf("format 5: %w", err))
	}
}

func markFormatVersion(db *sql.DB) {
	if _, err := db.Exec(`INSERT OR IGNORE INTO local_kv (key, value) VALUES (?, ?)`, formatVersionKey, []byte(strconv.Itoa(DataModelFormatVersion))); err != nil {
		panic(fmt.Errorf("format version: %w", err))
	}
}
