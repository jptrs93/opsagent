package migrate

import (
	"database/sql"
	"encoding/hex"
	"errors"
	"os"
)

// OpenLog opens the SQLite file of the new log and makes it when absent.
func OpenLog(path string) (*sql.DB, error) {
	f, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY, 0o600)
	if err != nil {
		return nil, err
	}
	if err := f.Close(); err != nil {
		return nil, err
	}
	return open(path, "rw")
}

// Converted reports whether the file at path holds a converted history.
func Converted(path string) (bool, error) {
	if _, err := os.Stat(path); errors.Is(err, os.ErrNotExist) {
		return false, nil
	}
	db, err := open(path, "ro")
	if err != nil {
		return false, err
	}
	defer db.Close()
	var tables int
	err = db.QueryRow("SELECT count(*) FROM sqlite_master WHERE name='conversion'").Scan(&tables)
	return tables == 1, err
}

// Position is how far a converted history reaches: the cut, the last
// source block it holds and the number of blocks it holds them in.
type Position struct {
	Cut, Through int64
	Blocks       uint64
	TenantID     string
}

// ReadPosition reads the position of the converted history at path without
// taking part in its writes.
func ReadPosition(path string) (Position, error) {
	db, err := open(path, "ro")
	if err != nil {
		return Position{}, err
	}
	defer db.Close()
	var p Position
	var tenant []byte
	err = db.QueryRow("SELECT cut, through, (SELECT COALESCE(MAX(seq),0) FROM blocks), (SELECT tenant_id FROM import_info) FROM conversion").Scan(&p.Cut, &p.Through, &p.Blocks, &tenant)
	p.TenantID = hex.EncodeToString(tenant)
	return p, err
}
