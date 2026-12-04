package sq

import (
	"database/sql"
	"errors"
	"fmt"
	"strconv"
)

const DataModelFormatVersion = 4

// convertedFromFormat is the oldest format Open converts. Format 2 is what
// v0.0.616 to v0.0.638 wrote.
const convertedFromFormat = 2

const formatVersionKey = "format_version"

const formatRefusal = "this database was last started by a release before v0.0.616: start this node on v0.0.616 and then on v0.0.638 before upgrading"

// requireDataModelFormat refuses a database this release cannot read and
// converts one of an earlier format that it can.
func requireDataModelFormat(db *sql.DB) {
	var tables int64
	if err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'`).Scan(&tables); err != nil {
		panic(fmt.Errorf("format check: %w", err))
	}
	if tables == 0 {
		return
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
	if version < convertedFromFormat {
		panic(formatRefusal)
	}
	if version > DataModelFormatVersion {
		panic(fmt.Sprintf("this database was written by a newer release (format %d, this binary reads %d)", version, DataModelFormatVersion))
	}
	if version < 3 {
		if err := convertToFormat3(db); err != nil {
			panic(fmt.Errorf("converting the database to format 3: %w", err))
		}
	}
	if version < 4 {
		if err := convertToFormat4(db); err != nil {
			panic(fmt.Errorf("converting the database to format 4: %w", err))
		}
	}
}

func markFormatVersion(db *sql.DB) {
	if _, err := db.Exec(`INSERT OR IGNORE INTO local_kv (key, value) VALUES (?, ?)`, formatVersionKey, []byte(strconv.Itoa(DataModelFormatVersion))); err != nil {
		panic(fmt.Errorf("format version: %w", err))
	}
}
