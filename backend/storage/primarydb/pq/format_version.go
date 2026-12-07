package pq

import (
	"database/sql"
	"errors"
	"fmt"
)

const DataModelFormatVersion = 7

// format6 is the format of v0.0.641 to v0.0.643, which Open converts once.
const format6 = 6

const formatRefusal = "this database was last started by a release before v0.0.641: start it on v0.0.641 once before upgrading"

const emptyRefusal = "this database is empty: the installer creates the database of a cluster"

func holdsTables(db *sql.DB) bool {
	var tables int64
	if err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'`).Scan(&tables); err != nil {
		panic(fmt.Errorf("format check: %w", err))
	}
	return tables != 0
}

// requireDataModelFormat returns the format of the database, which is this
// format or format 6. It refuses any other.
func requireDataModelFormat(db *sql.DB) int64 {
	if !holdsTables(db) {
		panic(emptyRefusal)
	}
	var present int64
	if err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'format_version'`).Scan(&present); err != nil {
		panic(fmt.Errorf("format check: %w", err))
	}
	if present == 0 {
		panic(formatRefusal)
	}
	var version int64
	switch err := db.QueryRow(`SELECT version FROM format_version WHERE id = 1`).Scan(&version); {
	case errors.Is(err, sql.ErrNoRows):
		panic(formatRefusal)
	case err != nil:
		panic(fmt.Errorf("format check: %w", err))
	case version < format6:
		panic(formatRefusal)
	case version > DataModelFormatVersion:
		panic(fmt.Sprintf("this database was written by a newer release (format %d, this binary reads %d)", version, DataModelFormatVersion))
	}
	return version
}

func markFormatVersion(db *sql.DB) {
	if _, err := db.Exec(`INSERT OR IGNORE INTO format_version (id, version) VALUES (1, ?)`, DataModelFormatVersion); err != nil {
		panic(fmt.Errorf("format version: %w", err))
	}
}
