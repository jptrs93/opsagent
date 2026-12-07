package sq

import (
	"context"
	"database/sql"
	"embed"
	"fmt"

	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

//go:embed sql/schema.sql
var schemaFiles embed.FS

//go:embed sql/migrations.sql
var migrations string

// Open opens (creating if needed) the secondary-local database and returns the
// query layer bound to it. All SQL — generated and hand-written — lives on
// *Queries. The schema and the format are written in one transaction: a
// process that stops inside its first open must leave a database with no
// table, which the next open takes, and not tables with no format, which it
// refuses.
func Open(dbPath string) *Queries {
	db := sqlitedb.MustOpen(dbPath)
	requireDataModelFormat(db)
	tx, err := db.Begin()
	if err != nil {
		panic(fmt.Errorf("applying the schema: %w", err))
	}
	defer tx.Rollback()
	sqlitedb.ApplySchema(tx, schemaFiles, "sql/schema.sql")
	markFormatVersion(tx)
	if err := tx.Commit(); err != nil {
		panic(fmt.Errorf("applying the schema: %w", err))
	}
	sqlitedb.ApplyMigrations(db, migrations)
	return New(db)
}

// sqlDB returns the underlying connection. Only valid on a Queries created by
// Open (not one bound to a transaction), which is the only place Tx starts.
func (q *Queries) sqlDB() *sql.DB {
	return q.db.(*sql.DB)
}

func (q *Queries) Close() error {
	return q.sqlDB().Close()
}

// Tx runs fn inside a transaction; the *Queries passed to fn is bound to that
// transaction, so both generated and custom methods called on it participate.
// A nil error commits, anything else rolls back.
func (q *Queries) Tx(ctx context.Context, fn func(*Queries) error) error {
	tx, err := q.sqlDB().BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if err := fn(q.WithTx(tx)); err != nil {
		return err
	}
	return tx.Commit()
}
