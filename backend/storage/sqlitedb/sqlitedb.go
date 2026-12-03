// Package sqlitedb holds the SQLite plumbing shared by the role-specific
// storage packages (primarydb, secondarydb): opening a database with the
// standard pragmas, applying embedded schema files, and re-running idempotent
// migrations. It knows nothing about either role's tables.
package sqlitedb

import (
	"context"
	"database/sql"
	"embed"
	"errors"
	"fmt"
	"io/fs"
	"log/slog"
	"strings"

	"github.com/jptrs93/goutil/logu"
	"modernc.org/sqlite"
)

const (
	codeBusy   = 5
	codeLocked = 6
)

// IsBusy reports whether err is a lock that was not obtained within the busy
// timeout. The statement did not run, and the database is intact.
func IsBusy(err error) bool {
	var e *sqlite.Error
	if !errors.As(err, &e) {
		return false
	}
	code := e.Code() & 0xff
	return code == codeBusy || code == codeLocked
}

func MustOpen(dbPath string) *sql.DB {
	return mustOpen(dbPath, "")
}

// MustOpenWriter acquires SQLite's writer reservation when a transaction begins.
// A read followed by a write can otherwise fail with SQLITE_BUSY_SNAPSHOT when
// an independently locked owner commits on another pooled connection.
func MustOpenWriter(dbPath string) *sql.DB {
	return mustOpen(dbPath, "&_txlock=immediate")
}

func mustOpen(dbPath, options string) *sql.DB {
	db, err := sql.Open("sqlite", "file:"+dbPath+"?_pragma=journal_mode(wal)&_pragma=busy_timeout(5000)"+options)
	if err != nil {
		panic(fmt.Sprintf("open sqlite: %v", err))
	}
	return db
}

type Execer interface {
	Exec(query string, args ...any) (sql.Result, error)
}

// ApplySchema executes every embedded schema file matching glob. Tables must
// have no cross-file dependencies, so the (sorted) glob order is enough.
func ApplySchema(db Execer, schemaFiles embed.FS, glob string) {
	names, err := fs.Glob(schemaFiles, glob)
	if err != nil {
		panic(fmt.Sprintf("glob schema files: %v", err))
	}
	for _, name := range names {
		stmts, err := fs.ReadFile(schemaFiles, name)
		if err != nil {
			panic(fmt.Sprintf("read %s: %v", name, err))
		}
		if _, err := db.Exec(string(stmts)); err != nil {
			panic(fmt.Sprintf("exec %s: %v", name, err))
		}
	}
}

func ApplyMigrations(db Execer, migrations string) {
	for _, stmt := range strings.Split(migrations, ";") {
		if !hasExecutableSQL(stmt) {
			continue
		}
		if _, err := db.Exec(stmt); err != nil {
			// Migrations re-run on every startup, so statements that already
			// reached their target state must be tolerated. SQLite lacks
			// IF [NOT] EXISTS on ADD/RENAME COLUMN, and a statement that reads a
			// table a prior migration dropped fails at prepare time even when no
			// rows would match. Treat those "already applied" errors as no-ops;
			// anything else is a real failure.
			if isAlreadyAppliedErr(err) {
				slog.DebugContext(logu.AddTag(context.Background(), "Store"),
					fmt.Sprintf("skipping already-applied migration stmt=%q", strings.TrimSpace(stmt)), "err", err)
				continue
			}
			panic(fmt.Sprintf("migration failed: %v\nstmt: %s", err, stmt))
		}
	}
}

// isAlreadyAppliedErr reports whether a migration error indicates the change is
// already in place: a RENAME of a column that no longer exists under the old
// name, an ADD of a column that already exists, or a reference to a table a
// prior migration already dropped.
func isAlreadyAppliedErr(err error) bool {
	msg := err.Error()
	return strings.Contains(msg, "no such column") ||
		strings.Contains(msg, "duplicate column name") ||
		strings.Contains(msg, "no such table")
}

func hasExecutableSQL(s string) bool {
	for _, line := range strings.Split(s, "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "--") {
			continue
		}
		return true
	}
	return false
}
