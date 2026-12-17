package migration

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"sync/atomic"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/storage/blocklog"
	"github.com/jptrs93/opsagent/backend/storage/disklog"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb2/migrate"
)

// Dir holds the storage of the next format under the data directory:
// log.db, the log in SQLite, and data, the data directory of the Rust
// primary. docs/engineering/go-storage-migration.md states the migration.
const Dir = "next"

type Stage int

const (
	// NotReady: nothing is migrated and the preparation is not complete.
	NotReady Stage = iota
	// Locked: the secrets store is locked, so the master cannot be opened.
	Locked
	// Failed: the migration or a later start of it met an error.
	Failed
	// Following: the history is rewritten and each block follows its commit.
	Following
)

type Progress struct {
	Stage  Stage
	Reason string
	// Migrated: the history is rewritten, whatever the stage.
	Migrated bool
	TenantID string
	Cut      int64
	Through  int64
	Blocks   uint64
}

func (p Progress) Wire() apigen.MigrationStorage {
	return apigen.MigrationStorage{
		Stage: apigen.MigrationStorageStage(p.Stage + 1), Reason: p.Reason, Migrated: p.Migrated,
		TenantID: p.TenantID, Cut: p.Cut, Through: p.Through, Blocks: p.Blocks,
	}
}

// Follower is the migrated storage of a running primary.
type Follower struct {
	session  *migrate.Session
	db       *sql.DB
	files    *blocklog.Log
	tenant   blocklog.TenantID
	pending  *migrate.Pending
	progress atomic.Pointer[Progress]
}

func (f *Follower) Prepare(ctx context.Context, b *apigen.Block) error {
	p, err := f.session.Prepare(ctx, b)
	if err != nil {
		return fmt.Errorf("block %d has no form in the next storage format: %w", b.BlockSeq, err)
	}
	f.pending = p
	return nil
}

func (f *Follower) Committed(ctx context.Context) error {
	sealed, err := f.pending.Commit()
	f.pending = nil
	if err != nil {
		return err
	}
	if sealed != nil {
		if err := disklog.Append(f.files, f.tenant, *sealed); err != nil {
			return err
		}
	}
	f.publish()
	return nil
}

func (f *Follower) publish() {
	s := f.session
	f.progress.Store(&Progress{Stage: Following, Migrated: true, TenantID: s.Report().TenantID, Cut: s.Cut(), Through: s.Through(), Blocks: s.Report().Blocks})
}

func (f *Follower) Close() {
	f.files.Close()
	f.db.Close()
}

// Storage is the storage migration of one primary: the follower attached
// to the engine, or why there is none.
type Storage struct {
	dir     string
	store   *state.Engine
	secrets *secrets.Manager
	cfg     *systemconfig.Service
	// The engine's write lock guards follower and stopped.
	follower *Follower
	stopped  Progress
}

// Progress of a nil Storage is that of a primary that migrates nothing.
func (s *Storage) Progress() Progress {
	if s == nil {
		return Progress{Stage: NotReady}
	}
	var p Progress
	s.store.View(func() {
		if s.follower == nil {
			p = s.stopped
		} else {
			p = *s.follower.progress.Load()
		}
	})
	return p
}

// Report is the account of the conversion a follower holds, read while no
// write runs.
func (s *Storage) Report() migrate.Report {
	var r migrate.Report
	s.store.View(func() { r = s.follower.session.Report() })
	return r
}

// Shared is the hostnames more than one deployment claims, with the
// deployment the next format publishes each for.
func (s *Storage) Shared() []migrate.Shared {
	var out []migrate.Shared
	s.store.View(func() { out = s.follower.session.Shared() })
	return out
}

// VerifySecrets opens every secret version of the next format and compares
// it with the value the cluster holds. It returns how many it opened of
// each kind.
func (s *Storage) VerifySecrets(ctx context.Context) (counts map[string]int, err error) {
	s.store.View(func() { counts, err = s.follower.session.VerifySecrets(ctx) })
	return counts, err
}

func (s *Storage) Close() {
	s.store.Mu.Lock()
	defer s.store.Mu.Unlock()
	s.detach()
}

func (s *Storage) detach() {
	if s.follower != nil {
		s.follower.Close()
		s.follower, s.store.Follower = nil, nil
	}
}

// Start migrates the history when the cluster is ready, or levels a history
// that is migrated, and attaches the follower to the engine. A cluster that
// is not ready, a locked secrets store and an error leave the primary as it
// was: the write log is not touched, and a later start tries again.
func Start(ctx context.Context, dataDir string, store *state.Engine, sm *secrets.Manager, cfg *systemconfig.Service) *Storage {
	s := &Storage{dir: filepath.Join(dataDir, Dir), store: store, secrets: sm, cfg: cfg}
	store.Mu.Lock()
	defer store.Mu.Unlock()
	s.attach(ctx)
	return s
}

// Refound drops the migrated history and migrates again. The founding
// record fixes the root key and the master of the next format, so a change
// of the root key founds the next format anew.
func (s *Storage) Refound(ctx context.Context) {
	s.store.Mu.Lock()
	defer s.store.Mu.Unlock()
	s.detach()
	if err := Discard(filepath.Dir(s.dir)); err != nil {
		s.stopped = Progress{Stage: Failed, Reason: err.Error()}
		slog.ErrorContext(ctx, "dropping the migrated history failed", "err", err)
		return
	}
	s.attach(ctx)
}

// Discard removes the storage of the next format under the data directory.
func Discard(dataDir string) error {
	return os.RemoveAll(filepath.Join(dataDir, Dir))
}

func (s *Storage) attach(ctx context.Context) {
	f, stopped := start(ctx, s.dir, s.store, s.secrets, s.cfg)
	if f == nil {
		log := slog.InfoContext
		if stopped.Stage == Failed {
			log = slog.ErrorContext
		}
		log(ctx, "the storage migration is not running: "+stopped.Reason)
		s.stopped = stopped
		return
	}
	s.follower, s.store.Follower = f, f
	p := f.progress.Load()
	slog.InfoContext(ctx, fmt.Sprintf("the storage migration follows the write log tenant=%v cut=%v through=%v blocks=%v", p.TenantID, p.Cut, p.Through, p.Blocks))
}

func start(ctx context.Context, dir string, store *state.Engine, sm *secrets.Manager, cfg *systemconfig.Service) (*Follower, Progress) {
	q := store.Queries()
	logPath := filepath.Join(dir, "log.db")
	migrated, err := migrate.Converted(logPath)
	failed := func(err error) (*Follower, Progress) {
		return nil, Progress{Stage: Failed, Migrated: migrated, Reason: err.Error()}
	}
	if err != nil {
		return failed(err)
	}
	if !migrated {
		if r := readiness(store, cfg); !r.Ready {
			return nil, Progress{Stage: NotReady, Reason: "the cluster is not ready for the migration"}
		}
	}
	prepared, held := secrets.PreparedFounding(q)
	if !held {
		return failed(errors.New("the history is migrated and the founding record is gone"))
	}
	master, err := sm.FoundingMaster(prepared)
	if errors.Is(err, secrets.ErrLocked) {
		return nil, Progress{Stage: Locked, Migrated: migrated, Reason: "the secrets store is locked"}
	}
	if err != nil {
		return failed(fmt.Errorf("opening the master of the next format: %w", err))
	}
	data := filepath.Join(dir, "data")
	if err := os.MkdirAll(data, 0o700); err != nil {
		return failed(err)
	}
	db, err := migrate.OpenLog(logPath)
	if err != nil {
		return failed(err)
	}
	keys := erru.Must(q.ListMigrationNodeKeys(ctx))
	keys[prepared.LeaderNodeID] = prepared.LeaderSigningPublicKey
	public := migrate.Founding{
		Nonce:                 prepared.Nonce,
		RootCommitment:        prepared.Root.Commitment(),
		RootSigningPublicKey:  prepared.RootSigningPublicKey,
		NodeSigningPublicKeys: keys,
	}
	session, err := migrate.Open(ctx, q, db, public, &migrate.Keys{
		Master:        master,
		Root:          prepared.Root,
		RecoverySlots: prepared.RecoverySlots,
		Open: func(s *apigen.Secret) ([]byte, error) {
			return sm.OpenSealed(s.ID, s.Sealed.Value)
		},
		Dir: data,
	})
	if err != nil {
		db.Close()
		return failed(err)
	}
	if !migrated {
		if err := session.Check(ctx); err != nil {
			db.Close()
			return failed(fmt.Errorf("the migrated history does not replay: %w", err))
		}
	}
	migrated = true
	files, err := blocklog.Open(data, blocklog.ChunkBytes)
	if err != nil {
		db.Close()
		return failed(err)
	}
	f := &Follower{session: session, db: db, files: files, tenant: session.Tenant()}
	if _, err := disklog.Level(ctx, db, files, f.tenant); err != nil {
		f.Close()
		return failed(err)
	}
	f.publish()
	return f, Progress{}
}
