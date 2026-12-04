package sq

import (
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func TestOpenStampsAFreshDatabaseAndReopensIt(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	Open(path).Close()
	db := sqlitedb.MustOpen(path)
	var raw []byte
	if err := db.QueryRow(`SELECT value FROM local_kv WHERE key = ?`, formatVersionKey).Scan(&raw); err != nil || string(raw) != "4" {
		t.Fatalf("format_version = %q, %v", raw, err)
	}
	db.Close()
	Open(path).Close()
}

func TestOpenRefusesADatabaseWithoutTheDataModelFormat(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	legacy := sqlitedb.MustOpen(path)
	if _, err := legacy.Exec(`CREATE TABLE local_kv (key TEXT PRIMARY KEY, value BLOB NOT NULL)`); err != nil {
		t.Fatal(err)
	}
	legacy.Close()
	defer func() {
		r := recover()
		if msg, _ := r.(string); r == nil || !strings.Contains(msg, "v0.0.641") {
			t.Fatalf("Open accepted a database without a format version: %v", r)
		}
	}()
	Open(path).Close()
}

func TestOpenRefusesADatabaseOfAnEarlierFormat(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	Open(path).Close()
	db := sqlitedb.MustOpen(path)
	if _, err := db.Exec(`UPDATE local_kv SET value = ? WHERE key = ?`, []byte("3"), formatVersionKey); err != nil {
		t.Fatal(err)
	}
	db.Close()
	defer func() {
		r := recover()
		if msg, _ := r.(string); r == nil || !strings.Contains(msg, "v0.0.641") {
			t.Fatalf("Open accepted a database of format 3: %v", r)
		}
	}()
	Open(path).Close()
}
