package pq

import (
	"context"
	"database/sql"
	"embed"
	"errors"
	"sync/atomic"

	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

//go:embed sql/schema*.sql
var schemaFiles embed.FS

//go:embed sql/migrations.sql
var migrations string

type rawDB interface {
	ExecContext(context.Context, string, ...interface{}) (sql.Result, error)
	QueryContext(context.Context, string, ...interface{}) (*sql.Rows, error)
	QueryRowContext(context.Context, string, ...interface{}) *sql.Row
}

type Queries struct {
	db *conn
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

func (d detached) QueryContext(ctx context.Context, query string, args ...interface{}) (*sql.Rows, error) {
	return d.tx.QueryContext(context.WithoutCancel(ctx), query, args...)
}

func (d detached) QueryRowContext(ctx context.Context, query string, args ...interface{}) *sql.Row {
	return d.tx.QueryRowContext(context.WithoutCancel(ctx), query, args...)
}

// failure is what a storage error does. It is shared by a store and the
// transactions it opens.
type failure struct {
	fatal  func(context.Context, error)
	closed atomic.Bool
}

// conn is the one place a statement reaches SQLite. A storage error stops the
// process here, so the callers of a query see a missing row, a caller that
// went away, a lock that was not obtained, and nothing else.
type conn struct {
	raw     rawDB
	root    *sql.DB
	inTx    bool
	failure *failure
}

func (c *conn) check(ctx context.Context, err error) error {
	if err == nil || errors.Is(err, sql.ErrNoRows) || c.failure == nil || c.failure.fatal == nil {
		return err
	}
	if c.failure.closed.Load() || sqlitedb.IsBusy(err) {
		return err
	}
	if !c.inTx && ctx.Err() != nil {
		return err
	}
	c.failure.fatal(ctx, err)
	return err
}

// stop ends the process on an error that is not a storage error: a mutation
// the reducer refuses.
func (c *conn) stop(ctx context.Context, err error) {
	if c.failure != nil && c.failure.fatal != nil {
		c.failure.fatal(ctx, err)
		return
	}
	panic(err)
}

func (c *conn) ExecContext(ctx context.Context, query string, args ...interface{}) (sql.Result, error) {
	result, err := c.raw.ExecContext(ctx, query, args...)
	return result, c.check(ctx, err)
}

func (c *conn) QueryContext(ctx context.Context, query string, args ...interface{}) (*rows, error) {
	r, err := c.raw.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, c.check(ctx, err)
	}
	return &rows{Rows: r, c: c, ctx: ctx}, nil
}

func (c *conn) QueryRowContext(ctx context.Context, query string, args ...interface{}) *row {
	return &row{Row: c.raw.QueryRowContext(ctx, query, args...), c: c, ctx: ctx}
}

type rows struct {
	*sql.Rows
	c   *conn
	ctx context.Context
}

func (r *rows) Next() bool {
	if r.Rows.Next() {
		return true
	}
	r.c.check(r.ctx, r.Rows.Err())
	return false
}

func (r *rows) Scan(dest ...any) error {
	return r.c.check(r.ctx, r.Rows.Scan(dest...))
}

type row struct {
	*sql.Row
	c   *conn
	ctx context.Context
}

func (r *row) Scan(dest ...any) error {
	return r.c.check(r.ctx, r.Row.Scan(dest...))
}

// OnStorageFailure sets what a storage error does: fn is called with it, and
// is expected to stop the process.
func (q *Queries) OnStorageFailure(fn func(context.Context, error)) {
	q.db.failure.fatal = fn
}

func Open(dbPath string) *Queries {
	db := sqlitedb.MustOpenWriter(dbPath)
	requireDataModelFormat(db)
	switch storedDataModelFormat(db) {
	case convertedFromFormat:
		convertFromFormat4(context.Background(), db, dbPath)
	case 5:
		convertFromFormat5(context.Background(), db, dbPath)
	}
	sqlitedb.ApplySchema(db, schemaFiles, "sql/schema*.sql")
	sqlitedb.ApplyMigrations(db, migrations)
	markFormatVersion(db)
	return &Queries{db: &conn{raw: db, root: db, failure: &failure{}}}
}

func (q *Queries) sqlDB() *sql.DB {
	return q.db.root
}

func (q *Queries) Close() error {
	q.db.failure.closed.Store(true)
	return q.sqlDB().Close()
}

// Begin opens a transaction and returns it with the queries that run in it.
// The caller commits it or rolls it back.
func (q *Queries) Begin(ctx context.Context) (*sql.Tx, *Queries, error) {
	inTx := &conn{root: q.db.root, inTx: true, failure: q.db.failure}
	tx, err := q.sqlDB().BeginTx(context.WithoutCancel(ctx), nil)
	if err != nil {
		return nil, nil, inTx.check(ctx, err)
	}
	inTx.raw = detached{tx}
	return tx, &Queries{db: inTx}, nil
}

func (q *Queries) Tx(ctx context.Context, fn func(*Queries) error) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	tx, inTx, err := q.Begin(ctx)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if err := fn(inTx); err != nil {
		return err
	}
	return inTx.db.check(ctx, tx.Commit())
}
