//go:build rustreplay

package disklog

import (
	"database/sql"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/storage/blocklog"
)

// The Rust engine recovers the log files as the Rust primary does at its
// start. OPD_REPLAY_DB names a converted log, as in the test of the converter.
func TestRustRecoversTheFiles(t *testing.T) {
	path := os.Getenv("OPD_REPLAY_DB")
	if path == "" {
		t.Skip("OPD_REPLAY_DB names no converted log")
	}
	db, err := sql.Open("sqlite", "file:"+path+"?mode=ro")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	var id []byte
	if err = db.QueryRow("SELECT tenant_id FROM import_info").Scan(&id); err != nil {
		t.Fatal(err)
	}
	data := filepath.Join(t.TempDir(), "data")
	if err = os.Mkdir(data, 0o700); err != nil {
		t.Fatal(err)
	}
	l, err := blocklog.Open(data, blocklog.ChunkBytes)
	if err != nil {
		t.Fatal(err)
	}
	if _, err = Level(t.Context(), db, l, blocklog.TenantID(id)); err != nil {
		t.Fatal(err)
	}
	l.Close()

	crates, err := filepath.Abs("../../../rust/crates")
	if err != nil {
		t.Fatal(err)
	}
	source, err := filepath.Abs("testdata/recover.rs")
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	manifest := fmt.Sprintf(`[workspace]
[package]
name="check-log"
edition="2024"
version="0.0.0"

[[bin]]
name="check-log"
path=%q

[dependencies]
blocklog={path=%q}
datamodel={path=%q}
engine={path=%q}
matstate={path=%q}
`, source, filepath.Join(crates, "blocklog"), filepath.Join(crates, "datamodel"), filepath.Join(crates, "engine"), filepath.Join(crates, "matstate"))
	if err = os.WriteFile(filepath.Join(dir, "Cargo.toml"), []byte(manifest), 0o600); err != nil {
		t.Fatal(err)
	}
	for pass := 0; pass < 2; pass++ {
		cmd := exec.CommandContext(t.Context(), "cargo", "run", "--quiet", "--", data, filepath.Join(dir, "state.mat"))
		cmd.Dir = dir
		cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
		if err = cmd.Run(); err != nil {
			t.Fatal(err)
		}
	}
}
