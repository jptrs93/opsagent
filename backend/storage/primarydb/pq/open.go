package pq

import (
	"context"
	"database/sql"
	"embed"
	"errors"
	"fmt"
	"sync/atomic"

	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

//go:embed sql/schema*.sql
var schemaFiles embed.FS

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

// addedColumns is the columns a release after v0.0.646 added to a table of
// format 7. An open adds each to a database that was created without it, and
// then runs fill, which states the column on the rows the database holds.
var addedColumns = []struct{ table, column, definition, fill string }{
	{"scheduled_instances", "pending_resource", "INTEGER NOT NULL DEFAULT 0", ""},
	{"scheduled_instance_status", "runner_devices", "TEXT NOT NULL DEFAULT ''", ""},
	{"scheduled_instance_status_history", "runner_devices", "TEXT NOT NULL DEFAULT ''", ""},
	{"scheduled_instances", "ending", "INTEGER NOT NULL DEFAULT 0", `UPDATE scheduled_instances SET ending = 1 WHERE state = 2`},
}

// instanceViewMarks is what removes the in_view mark of an instance from a
// database of a release up to v0.0.650, where a final instance could be in
// the view state. A version that only such an instance held in the view
// state leaves it first.
var instanceViewMarks = []string{
	`UPDATE deployment_versions SET in_view = 0 WHERE in_view = 1 AND deleted = 0
  AND NOT EXISTS (SELECT 1 FROM deployments d WHERE d.id = deployment_versions.deployment_id AND d.version = deployment_versions.version)
  AND NOT EXISTS (SELECT 1 FROM scheduled_instances i WHERE i.deployment_id = deployment_versions.deployment_id
    AND i.deployment_version = deployment_versions.version AND i.state != 2)`,
	`UPDATE deployment_versions SET in_view = 0 WHERE in_view = 1 AND deleted = 1
  AND NOT EXISTS (SELECT 1 FROM deployment_versions o WHERE o.deployment_id = deployment_versions.deployment_id AND o.deleted = 0 AND o.in_view = 1)`,
	`DROP INDEX IF EXISTS idx_scheduled_instances_view`,
	`ALTER TABLE scheduled_instances DROP COLUMN in_view`,
}

func hasColumn(db *sql.DB, table, column string) bool {
	var present int64
	if err := db.QueryRow(`SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?`, table, column).Scan(&present); err != nil {
		panic(fmt.Errorf("reading the columns of %s: %w", table, err))
	}
	return present != 0
}

func dropInstanceViewMarks(db *sql.DB) {
	if !hasColumn(db, "scheduled_instances", "in_view") {
		return
	}
	tx, err := db.Begin()
	if err != nil {
		panic(fmt.Errorf("removing scheduled_instances.in_view: %w", err))
	}
	defer tx.Rollback()
	for _, statement := range instanceViewMarks {
		if _, err := tx.Exec(statement); err != nil {
			panic(fmt.Errorf("removing scheduled_instances.in_view: %w", err))
		}
	}
	if err := tx.Commit(); err != nil {
		panic(fmt.Errorf("removing scheduled_instances.in_view: %w", err))
	}
}

func addColumns(db *sql.DB) {
	for _, c := range addedColumns {
		if hasColumn(db, c.table, c.column) {
			continue
		}
		if _, err := db.Exec(`ALTER TABLE ` + c.table + ` ADD COLUMN ` + c.column + ` ` + c.definition); err != nil {
			panic(fmt.Errorf("adding %s.%s: %w", c.table, c.column, err))
		}
		if c.fill == "" {
			continue
		}
		if _, err := db.Exec(c.fill); err != nil {
			panic(fmt.Errorf("filling %s.%s: %w", c.table, c.column, err))
		}
	}
}

func Open(dbPath string) *Queries {
	db := sqlitedb.MustOpenWriter(dbPath)
	requireDataModelFormat(db)
	addColumns(db)
	dropInstanceViewMarks(db)
	sqlitedb.ApplySchema(db, schemaFiles, "sql/schema*.sql")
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
