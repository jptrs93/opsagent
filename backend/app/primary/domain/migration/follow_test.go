package migration

import (
	"bytes"
	"encoding/hex"
	"net/netip"
	"os"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func (c cluster) start(t *testing.T) *Storage {
	t.Helper()
	s := Start(t.Context(), c.dir, c.store, c.secrets, c.cfg)
	t.Cleanup(s.Close)
	return s
}

func (c cluster) head() int64 {
	var seq int64
	c.store.View(func() { seq = c.store.Head().Block.BlockSeq })
	return seq
}

func (c cluster) secret(t *testing.T, name, value string) {
	t.Helper()
	if _, err := c.secrets.CreateInSystemSpace(name, []byte(value), c.store.Self()); err != nil {
		t.Fatal(err)
	}
}

// level fails unless the next format holds the write log to its head, in
// SQLite and in the log files.
func (c cluster) level(t *testing.T, s *Storage) Progress {
	t.Helper()
	p := s.Progress()
	if p.Stage != Following || !p.Migrated || p.Through != c.head() {
		t.Fatalf("at block %d of the write log the storage reads %+v", c.head(), p)
	}
	if held := s.follower.files.Head(s.follower.tenant); held != p.Blocks {
		t.Fatalf("the log files hold block %d and the next format block %d", held, p.Blocks)
	}
	if err := s.follower.session.Check(t.Context()); err != nil {
		t.Fatal(err)
	}
	return p
}

func TestAClusterThatIsNotReadyMigratesNothing(t *testing.T) {
	c := open(t)
	s := c.start(t)
	if p := s.Progress(); p.Stage != NotReady || p.Migrated {
		t.Fatalf("a cluster with no root key reads %+v", p)
	}
	if _, err := os.Stat(filepath.Join(c.dir, Dir)); !os.IsNotExist(err) {
		t.Fatalf("a cluster that is not ready holds storage of the next format: %v", err)
	}
	c.secret(t, "later", "value")
	if c.store.Follower != nil {
		t.Fatal("a follower is attached")
	}
}

func TestAReadyClusterMigratesAndFollowsEachBlock(t *testing.T) {
	c := open(t)
	if _, err := c.secrets.RotateRootKey(c.store.Self()); err != nil {
		t.Fatal(err)
	}
	worker := statetest.EnsureNode(c.store, "worker", "worker-cn", netip.MustParseAddr("192.0.2.2"), "")
	if _, err := c.store.Queries().SetMigrationNodeKey(t.Context(), worker, bytes.Repeat([]byte{1}, 32)); err != nil {
		t.Fatal(err)
	}
	c.secret(t, "before", "the value before the cut")
	cut := c.head()

	s := c.start(t)
	first := c.level(t, s)
	prepared, _ := secrets.Founding(c.store.Queries())
	if first.Cut != cut || first.TenantID != hex.EncodeToString(prepared.TenantID) {
		t.Fatalf("migrated at block %d, the storage reads %+v", cut, first)
	}

	c.secret(t, "after", "the value after the cut")
	second := c.level(t, s)
	if second.Cut != cut || second.Blocks != first.Blocks+1 {
		t.Fatalf("after one more block the storage reads %+v, from %+v", second, first)
	}

	// A start with nothing to do changes nothing.
	s.Close()
	s = c.start(t)
	if again := c.level(t, s); again != second {
		t.Fatalf("a second start reads %+v, from %+v", again, second)
	}

	// The write log gains a block the next format never saw, as when the
	// process stops between the two commits.
	s.Close()
	c.secret(t, "unseen", "the value of a block with no follower")
	s = c.start(t)
	if third := c.level(t, s); third.Blocks != second.Blocks+1 || third.Cut != cut {
		t.Fatalf("after a block with no follower the storage reads %+v", third)
	}
}

func TestANewRootKeyFoundsTheNextFormatAnew(t *testing.T) {
	c := open(t)
	if _, err := c.secrets.RotateRootKey(c.store.Self()); err != nil {
		t.Fatal(err)
	}
	c.secret(t, "kept", "value")
	s := c.start(t)
	first := c.level(t, s)
	if _, err := c.secrets.RotateRootKey(c.store.Self()); err != nil {
		t.Fatal(err)
	}
	s.Refound(t.Context())
	second := c.level(t, s)
	if second.TenantID == first.TenantID || second.Cut != c.head() {
		t.Fatalf("after a new root key the storage reads %+v, from %+v", second, first)
	}
}

func TestALockedSecretsStoreLeavesTheHistoryUnmigrated(t *testing.T) {
	c := open(t)
	if _, err := c.secrets.RotateRootKey(c.store.Self()); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(filepath.Join(c.dir, "machine.key")); err != nil {
		t.Fatal(err)
	}
	locked, err := secrets.Open(c.dir, c.store)
	if err != nil {
		t.Fatal(err)
	}
	c.secrets = locked
	if p := c.start(t).Progress(); p.Stage != Locked || p.Migrated {
		t.Fatalf("with the secrets store locked the storage reads %+v", p)
	}
}
