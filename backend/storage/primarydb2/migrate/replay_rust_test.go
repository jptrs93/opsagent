//go:build rustreplay

package migrate

import (
	"crypto/ecdsa"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"fmt"
	old "github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"os"
	"os/exec"
	"path/filepath"
	"testing"

	dm "github.com/jptrs93/opsagent/backend/apigen2"
	log "github.com/jptrs93/opsagent/backend/storage/primarydb2"
)

// Keep Cargo's lock file and the materialised database out of the source tree.
func TestRustReplay(t *testing.T) {
	ctx := t.Context()
	path := os.Getenv("OPD_REPLAY_DB")
	var assertion []byte
	if path == "" {
		src, dst := fixture(t)
		a, key := testCredential(t)
		source := pq.Open(src)
		err := source.Tx(ctx, func(q *pq.Queries) error {
			last, err := q.LastBlock(ctx)
			if err != nil {
				return err
			}
			w := q.OpenBlock(last, 9000)
			w.Begin(old.UserAuthor(7).InUserSession(3).Header(9000))
			w.Group(old.OperationGroup_OPERATION_GROUP_ENTITY_WRITES)
			u := old.User{ID: 1, Status: old.UserStatus_USER_STATUS_ACTIVE, Name: old.Some("fixture"), Authentication: old.UserAuthentication{WebAuthnID: []byte("test"), Credentials: []old.WebAuthnCredential{a, a}}}
			w.Apply(ctx, pq.UserMutation(pq.Create, u))
			w.End(ctx)
			_, err = w.Seal(ctx)
			return err
		})
		source.Close()
		if err != nil {
			t.Fatal(err)
		}
		rp := sha256.Sum256([]byte("example.org"))
		authData := append(rp[:], 5, 0, 0, 0, 1)
		challenge := base64.RawURLEncoding.EncodeToString(make([]byte, 32))
		client := []byte(fmt.Sprintf(`{"type":"webauthn.get","origin":"https://example.org","challenge":"%s","crossOrigin":false}`, challenge))
		hash := sha256.Sum256(client)
		message := sha256.Sum256(append(authData, hash[:]...))
		signature, err := ecdsa.SignASN1(rand.Reader, key, message[:])
		if err != nil {
			t.Fatal(err)
		}
		assertion = append(append(append([]byte{byte(len(signature))}, signature...), authData...), client...)
		if _, err := Run(ctx, src, dst, testFounding()); err != nil {
			t.Fatal(err)
		}
		path = dst
	}
	db, err := open(path, "ro")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	dir := t.TempDir()
	root, err := filepath.Abs("../../../../rust/crates")
	if err != nil {
		t.Fatal(err)
	}
	test, err := filepath.Abs("testdata/replay.rs")
	if err != nil {
		t.Fatal(err)
	}
	manifest := fmt.Sprintf(`[workspace]
[package]
name="check-import"
edition="2024"
version="0.0.0"

[[bin]]
name="check-import"
path=%q

[dependencies]
datamodel={path=%q}
engine={path=%q}
matstate={path=%q}
`, test, filepath.Join(root, "datamodel"), filepath.Join(root, "engine"), filepath.Join(root, "matstate"))
	if err := os.WriteFile(filepath.Join(dir, "Cargo.toml"), []byte(manifest), 0600); err != nil {
		t.Fatal(err)
	}
	cmd := exec.CommandContext(ctx, "cargo", "run", "--quiet")
	if assertion != nil {
		if err := os.WriteFile(filepath.Join(dir, "assertion"), assertion, 0600); err != nil {
			t.Fatal(err)
		}
	}
	cmd.Dir = dir
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	pipe, err := cmd.StdinPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err = cmd.Start(); err != nil {
		t.Fatal(err)
	}
	var tenant []byte
	if err := db.QueryRow("SELECT tenant_id FROM import_info").Scan(&tenant); err != nil {
		t.Fatal(err)
	}
	if _, err := pipe.Write(tenant); err != nil {
		t.Fatal(err)
	}
	err = log.Replay(ctx, db, func(b dm.Block) error {
		data, err := b.EncodeUnsigned()
		if err != nil {
			return err
		}
		if err = binary.Write(pipe, binary.LittleEndian, uint64(len(data))); err != nil {
			return err
		}
		_, err = pipe.Write(data)
		return err
	})
	pipe.Close()
	if result := cmd.Wait(); result != nil {
		t.Fatal(result)
	}
	if err != nil {
		t.Fatal(err)
	}
}
