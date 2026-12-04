package pq

import (
	"database/sql"
	"errors"
	"fmt"
)

const DataModelFormatVersion = 6

const convertedFromFormat = 4

const formatRefusal = "this database was last started by a release before v0.0.638: start it on v0.0.638 once before upgrading"

func storedDataModelFormat(db *sql.DB) int64 {
	var version int64
	err := db.QueryRow(`SELECT version FROM format_version WHERE id = 1`).Scan(&version)
	if err != nil {
		return 0
	}
	return version
}

const emptyRefusal = "this database is empty: the installer creates the database of a cluster"

func holdsTables(db *sql.DB) bool {
	var tables int64
	if err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'`).Scan(&tables); err != nil {
		panic(fmt.Errorf("format check: %w", err))
	}
	return tables != 0
}

func requireDataModelFormat(db *sql.DB) {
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
	case version < convertedFromFormat:
		panic(formatRefusal)
	case version > DataModelFormatVersion:
		panic(fmt.Sprintf("this database was written by a newer release (format %d, this binary reads %d)", version, DataModelFormatVersion))
	}
}

func markFormatVersion(db *sql.DB) {
	if _, err := db.Exec(`INSERT OR IGNORE INTO format_version (id, version) VALUES (1, ?)`, DataModelFormatVersion); err != nil {
		panic(fmt.Errorf("format version: %w", err))
	}
}
