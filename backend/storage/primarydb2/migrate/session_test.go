package migrate

import (
	"context"
	"database/sql"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func newLog(t *testing.T, path string) *sql.DB {
	t.Helper()
	f, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY, 0o600)
	if err != nil {
		t.Fatal(err)
	}
	f.Close()
	db, err := open(path, "rw")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	return db
}

func head(t *testing.T, db *sql.DB) (seq uint64, hashes string) {
	t.Helper()
	if err := db.QueryRow("SELECT seq, hex(core_hash)||hex(reported_hash)||hex(core_root)||hex(reported_root) FROM blocks ORDER BY seq DESC LIMIT 1").Scan(&seq, &hashes); err != nil {
		t.Fatal(err)
	}
	return seq, hashes
}

// write commits one block of the source. Between its seal and its commit it
// hands the block to during, as the engine of the primary does.
func write(t *testing.T, q *pq.Queries, at int64, during func(*old.Block) error, ms ...pq.Mutation) error {
	t.Helper()
	ctx := context.Background()
	return q.Tx(ctx, func(q *pq.Queries) error {
		last, err := q.LastBlock(ctx)
		if err != nil {
			return err
		}
		w := q.OpenBlock(last, at)
		w.Begin(old.UserAuthor(7).InUserSession(3).Header(at))
		w.Group(old.OperationGroup_OPERATION_GROUP_ENTITY_WRITES)
		w.Apply(ctx, ms...)
		w.End(ctx)
		b, err := w.Seal(ctx)
		if err != nil {
			return err
		}
		return during(b)
	})
}

func space(id uint64, name string) pq.Mutation {
	return pq.SpaceMutation(pq.Create, old.Space{ID: id, Name: name})
}

func TestASessionConvertsWhatRunConverts(t *testing.T) {
	ctx := t.Context()
	src, dst := fixture(t)
	if _, err := Run(ctx, src, dst, testFounding()); err != nil {
		t.Fatal(err)
	}
	whole, err := open(dst, "ro")
	if err != nil {
		t.Fatal(err)
	}
	defer whole.Close()
	q := pq.Open(src)
	defer q.Close()
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	s, err := Open(ctx, q, db, testFounding(), nil)
	if err != nil {
		t.Fatal(err)
	}
	if s.Cut() != 6 || s.Through() != 6 {
		t.Fatalf("cut %d, through %d", s.Cut(), s.Through())
	}
	wantSeq, want := head(t, whole)
	if seq, got := head(t, db); seq != wantSeq || got != want {
		t.Fatalf("the session wrote block %d with %s, and the whole run block %d with %s", seq, got, wantSeq, want)
	}
	if err = s.Check(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestASessionFollowsTheSource(t *testing.T) {
	ctx := t.Context()
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	path := filepath.Join(t.TempDir(), "log.db")
	db := newLog(t, path)
	s, err := Open(ctx, q, db, testFounding(), nil)
	if err != nil {
		t.Fatal(err)
	}
	before, _ := head(t, db)

	var pending *Pending
	err = write(t, q, 9000, func(b *old.Block) (err error) {
		pending, err = s.Prepare(ctx, b)
		return err
	}, space(40, "later"))
	if err != nil {
		t.Fatal(err)
	}
	if seq, _ := head(t, db); seq != before {
		t.Fatalf("the new log gained block %d before the commit", seq)
	}
	sealed, err := pending.Commit()
	if err != nil {
		t.Fatal(err)
	}
	seq, hashes := head(t, db)
	if sealed == nil || sealed.Seq != before+1 || seq != before+1 || s.Through() != 7 {
		t.Fatalf("sealed %+v, head %d, through %d", sealed, seq, s.Through())
	}
	if got := strings.ToUpper(hexOf(sealed.Seal)); got != hashes {
		t.Fatalf("the returned seal %s differs from the stored head %s", got, hashes)
	}
	if v := sealed.Core[0].Mutations[0].Value.(*dm.Space); v.ID != 40 || v.Name != "later" {
		t.Fatalf("converted %+v", v)
	}

	// The source commits and the process stops before the new log does.
	err = write(t, q, 9100, func(*old.Block) error { return nil }, space(41, "unseen"))
	if err != nil {
		t.Fatal(err)
	}
	reopened, err := Open(ctx, q, db, testFounding(), nil)
	if err != nil {
		t.Fatal(err)
	}
	if seq, _ := head(t, db); seq != before+2 || reopened.Through() != 8 || reopened.Cut() != 6 {
		t.Fatalf("head %d, through %d, cut %d", seq, reopened.Through(), reopened.Cut())
	}
	if err = reopened.Check(ctx); err != nil {
		t.Fatal(err)
	}
	if r, first := reopened.Report(), s.Report(); r.Blocks != first.Blocks+1 || r.TenantID != first.TenantID {
		t.Fatalf("report %+v after %+v", r, first)
	}
}

func TestARolledBackBlockLeavesNoTrace(t *testing.T) {
	ctx := t.Context()
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	s, err := Open(ctx, q, db, testFounding(), nil)
	if err != nil {
		t.Fatal(err)
	}
	before, hashes := head(t, db)
	refused := os.ErrInvalid
	err = write(t, q, 9000, func(b *old.Block) error {
		p, err := s.Prepare(ctx, b)
		if err != nil {
			return err
		}
		if err = p.Rollback(ctx); err != nil {
			return err
		}
		return refused
	}, space(40, "never"))
	if err != refused {
		t.Fatal(err)
	}
	if seq, got := head(t, db); seq != before || got != hashes || s.Through() != 6 {
		t.Fatalf("head %d, through %d", seq, s.Through())
	}
	var pending *Pending
	err = write(t, q, 9100, func(b *old.Block) (err error) {
		pending, err = s.Prepare(ctx, b)
		return err
	}, space(40, "kept"))
	if err != nil {
		t.Fatal(err)
	}
	sealed, err := pending.Commit()
	if err != nil {
		t.Fatal(err)
	}
	if v := sealed.Core[0].Mutations[0].Value.(*dm.Space); v.Name != "kept" {
		t.Fatalf("converted %+v", v)
	}
	if err = s.Check(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestABlockTheNewShapesCannotHoldIsRefused(t *testing.T) {
	ctx := t.Context()
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	s, err := Open(ctx, q, db, testFounding(), nil)
	if err != nil {
		t.Fatal(err)
	}
	before, hashes := head(t, db)
	passkey := old.WebAuthnCredential{ID: []byte("rsa"), Data: []byte{1, 2, 3}}
	user := old.User{ID: 30, Status: old.UserStatus_USER_STATUS_ACTIVE, Name: old.Some("rsa"), Authentication: old.UserAuthentication{WebAuthnID: []byte("rsa"), Credentials: []old.WebAuthnCredential{passkey}}}
	err = write(t, q, 9000, func(b *old.Block) error {
		_, err := s.Prepare(ctx, b)
		return err
	}, pq.UserMutation(pq.Create, user))
	if err == nil {
		t.Fatal("a passkey that is not ES256 was converted")
	}
	if seq, got := head(t, db); seq != before || got != hashes || s.Through() != 6 {
		t.Fatalf("head %d, through %d", seq, s.Through())
	}
	var pending *Pending
	err = write(t, q, 9100, func(b *old.Block) (err error) {
		pending, err = s.Prepare(ctx, b)
		return err
	}, space(40, "after"))
	if err != nil {
		t.Fatal(err)
	}
	if _, err = pending.Commit(); err != nil {
		t.Fatal(err)
	}
	if err = s.Check(ctx); err != nil {
		t.Fatal(err)
	}
}

func hexOf(s dm.BlockSeal) string {
	return fmt.Sprintf("%x%x%x%x", s.Core.Hash, s.Reported.Hash, s.Core.StateRoot, s.Reported.StateRoot)
}
