package pq

import (
	"context"
	"database/sql"
	"embed"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

//go:embed sql/schema*.sql
var schemaFiles embed.FS

//go:embed sql/migrations.sql
var migrations string

type DBTX interface {
	ExecContext(context.Context, string, ...interface{}) (sql.Result, error)
	PrepareContext(context.Context, string) (*sql.Stmt, error)
	QueryContext(context.Context, string, ...interface{}) (*sql.Rows, error)
	QueryRowContext(context.Context, string, ...interface{}) *sql.Row
}

type Queries struct {
	db      DBTX
	onApply func(ctx context.Context, q *Queries, seq int64, applied []apigen.CoreMutation)
}

// detached runs the statements of a transaction without the caller's
// cancellation. database/sql rolls a transaction back when its context ends,
// and a statement fails when its own context ends; either would undo the
// tables of a commit after state held in memory had been edited.
type detached struct {
	tx *sql.Tx
}

func (d detached) ExecContext(ctx context.Context, query string, args ...interface{}) (sql.Result, error) {
	return d.tx.ExecContext(context.WithoutCancel(ctx), query, args...)
}

func (d detached) PrepareContext(ctx context.Context, query string) (*sql.Stmt, error) {
	return d.tx.PrepareContext(context.WithoutCancel(ctx), query)
}

func (d detached) QueryContext(ctx context.Context, query string, args ...interface{}) (*sql.Rows, error) {
	return d.tx.QueryContext(context.WithoutCancel(ctx), query, args...)
}

func (d detached) QueryRowContext(ctx context.Context, query string, args ...interface{}) *sql.Row {
	return d.tx.QueryRowContext(context.WithoutCancel(ctx), query, args...)
}

func (q *Queries) OnApply(fn func(ctx context.Context, q *Queries, seq int64, applied []apigen.CoreMutation)) {
	q.onApply = fn
}

type conn struct {
	DBTX
	root *sql.DB
}

func Open(dbPath string) *Queries {
	db := sqlitedb.MustOpenWriter(dbPath)
	requireDataModelFormat(db)
	if storedDataModelFormat(db) == convertedFromFormat {
		convertToFormat3(context.Background(), db, dbPath)
	}
	if storedDataModelFormat(db) == format3 {
		convertToFormat4(context.Background(), db, dbPath)
	}
	sqlitedb.ApplySchema(db, schemaFiles, "sql/schema*.sql")
	sqlitedb.ApplyMigrations(db, migrations)
	markFormatVersion(db)
	seedWriteLogGenesis(db)
	return &Queries{db: &conn{DBTX: db, root: db}}
}

func (q *Queries) conn() *conn {
	return q.db.(*conn)
}

func (q *Queries) sqlDB() *sql.DB {
	return q.conn().root
}

func (q *Queries) Close() error {
	return q.sqlDB().Close()
}

func (q *Queries) Tx(ctx context.Context, fn func(*Queries) error) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	tx, err := q.sqlDB().BeginTx(context.WithoutCancel(ctx), nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	transaction := &Queries{db: &conn{DBTX: detached{tx}}}
	if err := fn(transaction); err != nil {
		return err
	}
	return tx.Commit()
}
