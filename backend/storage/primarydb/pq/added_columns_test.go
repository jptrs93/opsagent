package pq

import (
	"path/filepath"
	"testing"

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
