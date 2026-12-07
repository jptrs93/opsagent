package sq

import (
	"context"
	"database/sql"
	"embed"

	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

//go:embed sql/schema.sql
var schemaFiles embed.FS

//go:embed sql/migrations.sql
var migrations string

// Open opens (creating if needed) the secondary-local database and returns the
// query layer bound to it. All SQL — generated and hand-written — lives on
// *Queries.
func Open(dbPath string) *Queries {
	db := sqlitedb.MustOpen(dbPath)
	format := requireDataModelFormat(db)
	sqlitedb.ApplySchema(db, schemaFiles, "sql/schema.sql")
	sqlitedb.ApplyMigrations(db, migrations)
	if format == 4 {
		convertFormat4(db)
	}
	markFormatVersion(db)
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
