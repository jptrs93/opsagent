package sq

import (
	"database/sql"
	"fmt"
	"strconv"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// convertToFormat3 rewrites the assignments a node cached. Through v0.0.638
// a deployment record carried its meta in field 2. It carries the metadata
// of its write in field 3 now, and a record that is read with no conversion
// states version 0 until the primary sends the node its assignments again.
// The stored projection tree is left as it is: a node reads its network and
// its ACME attempts from it, which hold no record, and the first snapshot of
// a session replaces it.
func convertToFormat3(db *sql.DB) error {
	tx, err := db.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	rows, err := tx.Query(`SELECT instance_id, blob FROM local_scheduled_instance_cache`)
	if err != nil {
		return err
	}
	converted := map[uint64][]byte{}
	for rows.Next() {
		var id uint64
		var blob []byte
		if err := rows.Scan(&id, &blob); err != nil {
			rows.Close()
			return err
		}
		state, err := apigen.DecodeInstanceState(blob)
		if err != nil {
			rows.Close()
			return fmt.Errorf("decoding the cached assignment of instance %d: %w", id, err)
		}
		found, err := state.Config.AdoptFormerMeta()
		if err != nil {
			rows.Close()
			return fmt.Errorf("reading the former meta of instance %d: %w", id, err)
		}
		if found {
			converted[id] = state.Encode()
		}
	}
	rows.Close()
	if err := rows.Err(); err != nil {
		return err
	}
	for id, blob := range converted {
		if _, err := tx.Exec(`UPDATE local_scheduled_instance_cache SET blob = ? WHERE instance_id = ?`, blob, id); err != nil {
			return err
		}
	}
	if _, err := tx.Exec(`UPDATE local_kv SET value = ? WHERE key = ?`, []byte(strconv.Itoa(3)), formatVersionKey); err != nil {
		return err
	}
	return tx.Commit()
}
