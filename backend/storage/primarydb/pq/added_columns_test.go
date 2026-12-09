package pq

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func TestAnOpenAddsTheColumnsOfALaterRelease(t *testing.T) {
	path := filepath.Join(t.TempDir(), "primary.db")
	q := openForTest(path)
	if err := q.Close(); err != nil {
		t.Fatal(err)
	}
	db := sqlitedb.MustOpenWriter(path)
	for _, c := range addedColumns {
		if _, err := db.Exec(`ALTER TABLE ` + c.table + ` DROP COLUMN ` + c.column); err != nil {
			t.Fatal(err)
		}
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}

	q = Open(path)
	defer q.Close()
	for _, c := range addedColumns {
		var present int
		if err := q.sqlDB().QueryRow(`SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?`, c.table, c.column).Scan(&present); err != nil {
			t.Fatal(err)
		}
		if present != 1 {
			t.Fatalf("an open left %s without the column %s", c.table, c.column)
		}
	}
	addColumns(q.sqlDB())
}

func TestAnOpenRemovesTheViewMarkOfAnInstanceAndStatesTheEndingOfAFinalOne(t *testing.T) {
	ctx := context.Background()
	path := filepath.Join(t.TempDir(), "primary.db")
	q := openForTest(path)
	stateForTest(t, q)
	if err := q.Close(); err != nil {
		t.Fatal(err)
	}
	db := sqlitedb.MustOpenWriter(path)
	for _, statement := range []string{
		`ALTER TABLE scheduled_instances DROP COLUMN ending`,
		`ALTER TABLE scheduled_instances ADD COLUMN in_view INTEGER NOT NULL DEFAULT 1`,
		`CREATE INDEX idx_scheduled_instances_view ON scheduled_instances (id) WHERE in_view = 1`,
		`UPDATE deployment_versions SET in_view = 1 WHERE deployment_id = 42 AND version = 1`,
	} {
		if _, err := db.Exec(statement); err != nil {
			t.Fatal(err)
		}
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}

	q = Open(path)
	defer q.Close()
	if hasColumn(q.sqlDB(), "scheduled_instances", "in_view") {
		t.Fatal("an open left the view mark of an instance")
	}
	if view, err := q.ListViewVersionsOf(ctx, 42); err != nil || len(view) != 1 || view[0].Version() != 2 {
		t.Fatalf("the versions of the view state = %+v, %v, want the current one alone", view, err)
	}
	if final, err := q.GetInstance(ctx, 5); err != nil || !final.Value.State.IsFinal() || final.Value.Ending != apigen.InstanceEnding_INSTANCE_ENDING_CONFIRMED {
		t.Fatalf("the final instance = %+v, %v, want it confirmed", final, err)
	}
	if running, err := q.GetInstance(ctx, 6); err != nil || running.Value.State.IsFinal() || running.Value.Ending != 0 {
		t.Fatalf("the instance that is not final = %+v, %v, want no ending", running, err)
	}
	if view, err := q.ListNonFinalInstancesForDeployment(ctx, 42); err != nil || len(view) != 1 || view[0].InstanceID != 6 {
		t.Fatalf("the instances of the view state = %+v, %v", view, err)
	}
	dropInstanceViewMarks(q.sqlDB())
}
