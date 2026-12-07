// Package secrets implements opendeploy's primary-only secrets store.
//
// Design: envelope encryption with a small key hierarchy.
//
//   - A single 32-byte Secrets Master Key (SMK) encrypts every secret value
//     (XChaCha20-Poly1305, with the owning secret's stable id bound as
//     associated data so a ciphertext cannot be moved to a different secret —
//     and renames, moves, and new versions never re-encrypt older rows).
//   - The SMK is never stored in the clear. It is stored wrapped: in one
//     keyslot per node (the SMK sealed under a random key kept in
//     {dataDir}/machine.key, 0600, for unattended boot) and in each root key
//     (the SMK sealed under an Argon2id-derived key from the root key of the
//     cluster, which the installer makes and prints).
//
// The machine key lives outside the database and outside backups, so a leaked
// DB/backup is useless without either the on-box machine.key or the root
// key. On a fresh machine: restore the DB backup, then Unlock with the root
// key — this re-derives the SMK and writes a new machine.key.
//
// OpenDeploy's own key material (cluster and workload CAs, the web UI CA and
// bundle, the ACME account key) lives in the same event log as user secrets,
// in space 0. Nothing user-facing can list, reveal, or reference a space 0
// value; the authz layer refuses it before any grant is consulted.
//
// The secret_keyslots, root_keys and secret_event_log tables are PRIMARY-ONLY: the
// cluster feeder never replicates them (it only ships deployment
// plain values/status), so secrets never reach a secondary's database.
package secrets

import (
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/base32"
	"errors"
	"fmt"
	"log/slog"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"

	"golang.org/x/crypto/argon2"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/machinekey"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const (
	TLSCertPEMSecretName = "opendeploy.tls.pem"

	keyLen              = machinekey.KeyLen // 32
	saltLen             = 16
	rootKeyEntropyBytes = 32 // 256 bits -> 52 base32 chars

	machineSlotAAD = "opendeploy-keyslot:machine"
	// The wraps of the root keys of clusters from before the RootKey entity
	// were sealed with these bytes. Changing them stops those keys from
	// opening.
	rootKeyAAD = "opendeploy-keyslot:recovery"

	// Argon2id parameters for deriving a KEK from the root key. Tuned for
	// an interactive break-glass operation, not a hot path.
	argon2Time    = 3
	argon2Memory  = 64 * 1024 // 64 MiB
	argon2Threads = 4
)

// ErrLocked is returned by write/read operations when the SMK is not loaded
// (the store is locked and awaiting an unlock with the root key).
var ErrLocked = errors.New("secrets store is locked")

// The root key of a cluster opens the wrap of an unrevoked RootKey: it opens
// the SMK when the machine key is lost, and a request that carries it
// creates or recovers a cluster admin. It is generated and never chosen.
var ErrNoRootKey = errors.New("no root key configured")

var ErrInvalidRootKey = errors.New("invalid root key")

// ErrNotNodeDependent is returned when a node asks for a secret that is not
// a dependent of its projection.
var ErrNotNodeDependent = errors.New("secret is not a dependent of the node's projection")

// Keyslot is a copy of the SMK wrapped under the machine key of a node, as
// persisted in secret_keyslots. ID is the keyslot entity id, 0 before the
// slot is first written.
type Keyslot struct {
	ID         uint64
	NodeID     uint64
	SMKVersion uint32
	WrappedSMK []byte
	Nonce      []byte
}

// Record is an encrypted secret version row as persisted in secret_versions,
// joined with its owning identity's name and space for metadata.
type Record struct {
	SecretID   uint64 // stable identity id
	Key        string
	Version    uint32
	SpaceID    uint64
	SMKVersion uint32
	Ciphertext []byte
	Nonce      []byte
	CreatedAt  int64 // epoch ms
}

// Meta describes a secret version WITHOUT its value.
type Meta struct {
	SecretID  uint64
	Key       string
	Version   uint32
	SpaceID   uint64
	CreatedAt time.Time
}

type SealedValue struct {
	SMKVersion uint32
	Ciphertext []byte
	Nonce      []byte
}

// SealFunc seals a plaintext for the given identity id. The store calls it
// inside the write transaction, once the id is known — the AAD binds it, so
// the ciphertext cannot exist earlier.
type SealFunc func(secretID uint64) (SealedValue, error)

const (
	defaultUserSpaceID uint64 = 1
	systemSpaceID      uint64 = 0
)

// Manager owns the in-memory SMK. It holds no secret: it reads each version
// from the tables of the state. It is safe for concurrent use.
//
// The machine keyslot always holds AEAD(SMK, KEK) regardless of which
// machinekey.Provider supplied the KEK, so Phase 3 (TPM sealing) plugs in
// without touching the DB format. See docs/engineering/secrets.md.
type Manager struct {
	// ctx is the component root logging context, tagged at construction.
	ctx        context.Context
	store      *state.Engine
	q          *pq.Queries
	nodeID     uint64
	machineKey machinekey.Provider

	mu      sync.RWMutex
	smk     []byte // nil => locked
	version uint32
	// key is the SMK as the engine reads it to seal the value a write
	// states, with no lock: a method of the manager holds mu while its
	// write waits for the engine.
	key atomic.Pointer[sealKey]
}

type sealKey struct {
	smk     []byte
	version uint32
}

// setKeyLocked sets the SMK. Caller must hold m.mu, or be the one holder of
// a manager that is not shared yet.
func (m *Manager) setKeyLocked(smk []byte, version uint32) {
	m.smk, m.version = smk, version
	m.key.Store(&sealKey{smk: smk, version: version})
}

// sealStated seals the value a write states of a secret, for the engine.
func (m *Manager) sealStated(secretID uint64, value []byte) (apigen.SealedSecret, bool) {
	key := m.key.Load()
	if key == nil {
		return apigen.SealedSecret{}, false
	}
	ct, nonce, err := aeadSeal(key.smk, value, secretAAD(secretID))
	if err != nil {
		panic(fmt.Sprintf("sealing secret %d: %v", secretID, err))
	}
	return apigen.SealedSecret{SmkVersion: key.version, Ciphertext: ct, Nonce: nonce}, true
}

// resealStated seals the value of a secret again for the clone a move makes
// of it, for the engine. The associated data of a sealed value is the id of
// its secret, so the clone cannot keep the sealed value of its source.
func (m *Manager) resealStated(sealed apigen.SealedSecret, from, to uint64) (apigen.SealedSecret, error) {
	key := m.key.Load()
	if key == nil {
		return apigen.SealedSecret{}, state.ErrSecretsLocked
	}
	value, err := aeadOpen(key.smk, sealed.Ciphertext, sealed.Nonce, secretAAD(from))
	if err != nil {
		return apigen.SealedSecret{}, fmt.Errorf("decrypting secret %d: %w", from, err)
	}
	defer Zero(value)
	ct, nonce, err := aeadSeal(key.smk, value, secretAAD(to))
	if err != nil {
		panic(fmt.Sprintf("sealing secret %d: %v", to, err))
	}
	return apigen.SealedSecret{SmkVersion: key.version, Ciphertext: ct, Nonce: nonce}, nil
}

// Initialize creates the secrets master key and local machine key for a new
// primary. Open deliberately does not perform this state transition.
func Initialize(dataDir string, store *state.Engine) (*Manager, error) {
	m := newManager(dataDir, store)
	if initialized(m.q) {
		return nil, fmt.Errorf("secrets store is already initialized")
	}
	if err := m.initFirstRun(); err != nil {
		return nil, fmt.Errorf("initializing secrets store: %w", err)
	}
	slog.InfoContext(m.ctx, "secrets store initialized")
	return m, nil
}

// Open loads an initialized secrets store. A missing/invalid machine.key leaves
// the store locked so it can be unlocked with the root key.
func Open(dataDir string, store *state.Engine) (*Manager, error) {
	m := newManager(dataDir, store)
	if err := promoteFormerRootKey(store); err != nil {
		return nil, fmt.Errorf("moving the root key into a RootKey: %w", err)
	}

	slots := listKeyslots(m.q)
	if _, ok := findSlot(slots, m.nodeID); !ok {
		if !initialized(m.q) {
			return nil, fmt.Errorf("secrets store is not initialized")
		}
		slog.WarnContext(m.ctx, "secrets store has no machine keyslot for this node; locked until it is unlocked with the root key")
		return m, nil
	}

	if err := m.unlockWithMachineKey(slots); err != nil {
		slog.WarnContext(m.ctx, "secrets store locked: could not unlock with machine key; use the root key to unlock", "err", err)
		return m, nil
	}
	slog.InfoContext(m.ctx, "secrets store unlocked")
	if len(unrevokedRootKeys(m.q)) == 0 {
		slog.WarnContext(m.ctx, "the cluster has no root key: make one under Settings, or with `opendeploy primary new-root-key` on this host while the primary is stopped")
	}
	return m, nil
}

func newManager(dataDir string, store *state.Engine) *Manager {
	m := &Manager{
		ctx:        logu.AddTag(context.Background(), "Secrets"),
		store:      store,
		q:          store.Queries(),
		nodeID:     store.Self().ID,
		machineKey: &machinekey.File{Path: filepath.Join(dataDir, machinekey.FileName)},
	}
	store.SetSecretSealer(m.sealStated)
	store.SetSecretResealer(m.resealStated)
	return m
}

// record is one version of a secret as the state holds it.
func (m *Manager) record(ref apigen.ValueRef) (Record, bool) {
	row, err := m.q.GetSecretVersionJoined(context.Background(), ref)
	if errors.Is(err, sql.ErrNoRows) {
		return Record{}, false
	}
	if err != nil {
		panic(fmt.Sprintf("reading secret %s: %v", ref, err))
	}
	return recordOf(row), true
}

// openRecordLocked decrypts one version row. Caller must hold m.mu
// (read) with m.smk set.
func (m *Manager) openRecordLocked(rec Record) ([]byte, error) {
	return aeadOpen(m.smk, rec.Ciphertext, rec.Nonce, secretAAD(rec.SecretID))
}

// RevealByRef returns the decrypted value of a single secret value on
// explicit request. ErrLocked when the store is locked, laws.ErrSecretNotFound when no
// such value exists. The space of the secret plays no part: the caller's
// path has decided that the reference may be read.
func (m *Manager) RevealByRef(ref apigen.ValueRef) ([]byte, error) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	if m.smk == nil {
		return nil, ErrLocked
	}
	rec, ok := m.record(ref)
	if !ok {
		return nil, laws.ErrSecretNotFound
	}
	pt, err := m.openRecordLocked(rec)
	if err != nil {
		return nil, fmt.Errorf("decrypting secret %s: %w", ref, err)
	}
	return pt, nil
}

// resolveMany decrypts the requested secrets as one batch.
func (m *Manager) resolveMany(refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	if m.smk == nil {
		return nil, ErrLocked
	}
	out := make(map[apigen.ValueRef]string, len(refs))
	for _, ref := range refs {
		if !ref.Valid() {
			return nil, fmt.Errorf("secret id and version are required")
		}
		if _, ok := out[ref]; ok {
			continue
		}
		rec, ok := m.record(ref)
		if !ok {
			return nil, fmt.Errorf("%w: %s", laws.ErrSecretNotFound, ref)
		}
		pt, err := m.openRecordLocked(rec)
		if err != nil {
			return nil, fmt.Errorf("decrypting secret %s: %w", ref, err)
		}
		out[ref] = string(pt)
	}
	return out, nil
}

// MetaByRef describes a secret value (never the value itself). Works while
// locked: metadata needs no decryption.
func (m *Manager) MetaByRef(ref apigen.ValueRef) (Meta, bool) {
	rec, ok := m.record(ref)
	if !ok {
		return Meta{}, false
	}
	return rec.meta(), true
}

// latestRecordByName is the newest version of the secret of a name in the
// root of a space.
func (m *Manager) latestRecordByName(spaceID uint64, name string) (Record, bool) {
	id, ok := idByNameInSpace(m.q, spaceID, name)
	if !ok {
		return Record{}, false
	}
	cur, err := currentSecret(context.Background(), m.q, id)
	if errors.Is(err, laws.ErrValueNotFound) {
		return Record{}, false
	}
	if err != nil {
		panic(fmt.Sprintf("reading secret %d: %v", id, err))
	}
	return recordOf(cur.SecretVersionJoined), true
}

// Create creates a new secret with its first version in directoryID (0 = the
// space root) of spaceID (0 = the default space). value is encrypted under the
// SMK before it touches disk. Returns the version's metadata (never its value).
func (m *Manager) Create(name string, value []byte, author apigen.Author, spaceID, directoryID uint64) (Meta, error) {
	return m.createLocked(name, value, author, spaceID, directoryID)
}

func (m *Manager) createLocked(name string, value []byte, author apigen.Author, spaceID, directoryID uint64) (Meta, error) {
	name = strings.TrimSpace(name)
	if name == "" {
		return Meta{}, errors.New("secret name is required")
	}
	if spaceID == 0 {
		spaceID = defaultUserSpaceID
	}
	return m.createInSpace(name, value, author, spaceID, directoryID)
}

// CreateInSystemSpace creates a cluster admin's secret in the root of space
// 0. A name under the reserved prefix is refused.
func (m *Manager) CreateInSystemSpace(name string, value []byte, author apigen.Author) (Meta, error) {
	name = strings.TrimSpace(name)
	if name == "" {
		return Meta{}, errors.New("secret name is required")
	}
	if laws.SecretIsInternal(systemSpaceID, name) {
		return Meta{}, laws.ErrSecretReservedName
	}
	return m.createInSpace(name, value, author, systemSpaceID, 0)
}

func (m *Manager) createInSpace(name string, value []byte, author apigen.Author, spaceID, directoryID uint64) (Meta, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.smk == nil {
		return Meta{}, ErrLocked
	}
	rec, err := CreateWithVersion(m.store, name, spaceID, directoryID, author, m.sealFuncLocked(value))
	if err != nil {
		return Meta{}, err
	}
	return rec.meta(), nil
}

// SetByName creates the secret in the root of the default space, or gives
// it its next value if the name already exists there. Used by install/restore
// flows that provision well-known secrets.
func (m *Manager) SetByName(name string, value []byte) (Meta, error) {
	return m.stateValue(defaultUserSpaceID, strings.TrimSpace(name), value)
}

// stateValue states the value of the secret of a name in the root of a
// space, as the node of the primary: a write of the group of secret values,
// which creates the secret or gives it its next value. The engine seals the
// value.
func (m *Manager) stateValue(spaceID uint64, name string, value []byte) (Meta, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	ctx := context.Background()
	secret := apigen.Secret{Fs: apigen.SecretFs{Key: name}, SpaceID: spaceID, Value: value}
	mutation := apigen.SecretValueMutationOf(apigen.MutationKind_MUTATION_KIND_CREATE, 1, secret)
	if id, ok := idByNameInSpace(m.q, spaceID, name); ok {
		md, err := m.q.MetadataOf(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET, id)
		if err != nil {
			return Meta{}, err
		}
		secret.ID = id
		mutation = apigen.SecretValueMutationOf(apigen.MutationKind_MUTATION_KIND_UPDATE, md.Authorship.Version+1, secret)
	}
	receipt, err := m.store.Submit(ctx, state.Operation{
		Author: m.store.Self(), Group: apigen.OperationGroup_OPERATION_GROUP_SECRET_VALUE, Mutations: []apigen.Mutation{mutation},
	}).Wait(ctx)
	if errors.Is(err, state.ErrSecretsLocked) {
		return Meta{}, ErrLocked
	}
	if err != nil {
		return Meta{}, err
	}
	cur, err := currentSecret(ctx, m.q, receipt.Applied[0].Mutation.EntityID())
	if err != nil {
		return Meta{}, err
	}
	return recordOf(cur.SecretVersionJoined).meta(), nil
}

// sealFuncLocked builds the store's seal callback over the current SMK.
// Caller must hold m.mu with m.smk set; the store invokes the callback inside
// its write transaction while that lock is still held.
func (m *Manager) sealFuncLocked(value []byte) SealFunc {
	return func(secretID uint64) (SealedValue, error) {
		ct, nonce, err := aeadSeal(m.smk, value, secretAAD(secretID))
		if err != nil {
			return SealedValue{}, err
		}
		return SealedValue{SMKVersion: m.version, Ciphertext: ct, Nonce: nonce}, nil
	}
}

// SetInternal creates an internal secret in the root of space 0, or gives it
// its next value.
func (m *Manager) SetInternal(name string, value []byte) error {
	name = strings.TrimSpace(name)
	if !strings.HasPrefix(name, laws.InternalSecretPrefix) {
		return fmt.Errorf("internal secret name %q is not under %s", name, laws.InternalSecretPrefix)
	}
	_, err := m.stateValue(systemSpaceID, name, value)
	return err
}

// RevealInternal decrypts the current value of an OpenDeploy-managed secret in
// space 0. It requires the store to be unlocked.
func (m *Manager) RevealInternal(name string) ([]byte, error) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	if m.smk == nil {
		return nil, ErrLocked
	}
	rec, ok := m.latestRecordByName(systemSpaceID, name)
	if !ok {
		return nil, laws.ErrSecretNotFound
	}
	pt, err := m.openRecordLocked(rec)
	if err != nil {
		return nil, fmt.Errorf("decrypting internal secret %q: %w", name, err)
	}
	return pt, nil
}

func (m *Manager) Status() (unlocked, rootKeyConfigured bool) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	unlocked = m.smk != nil
	rootKeyConfigured = len(unrevokedRootKeys(m.q)) != 0
	return
}

// RootKeyRotationDue reports whether the root key is one no user made: the
// one the installer printed, the one a command on the host printed, or the
// one an open moved into a RootKey.
func (m *Manager) RootKeyRotationDue() bool {
	for _, k := range unrevokedRootKeys(m.q) {
		if k.Meta.Authorship.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER {
			return true
		}
	}
	return false
}

// VerifyRootKey returns the id of the unrevoked RootKey that code opens.
func (m *Manager) VerifyRootKey(code string) (uint64, error) {
	id, smk, _, err := openRootKey(m.q, code)
	Zero(smk)
	return id, err
}

// A revoked RootKey still holds its wrap, so it must not be tried here.
func openRootKey(q *pq.Queries, code string) (id uint64, smk []byte, smkVersion uint32, err error) {
	keys := unrevokedRootKeys(q)
	if len(keys) == 0 {
		return 0, nil, 0, ErrNoRootKey
	}
	for _, k := range keys {
		smk, err := aeadOpen(rootKeyKEK(code, k.Key.KdfSalt), k.Key.WrappedSmk, k.Key.Nonce, []byte(rootKeyAAD))
		if err == nil {
			return k.Key.ID, smk, k.Key.SmkVersion, nil
		}
	}
	return 0, nil, 0, ErrInvalidRootKey
}

func rootKeyKEK(code string, salt []byte) []byte {
	return argon2.IDKey([]byte(normalizeCode(code)), salt, argon2Time, argon2Memory, argon2Threads, keyLen)
}

// RotateRootKey creates a RootKey, revokes every other one and returns the
// new root key. The key is returned exactly once and is never stored: only
// the SMK wrapped under its Argon2id key is persisted.
func (m *Manager) RotateRootKey(author apigen.Author) (string, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.smk == nil {
		return "", ErrLocked
	}
	code, err := generateRootKey()
	if err != nil {
		return "", err
	}
	salt := make([]byte, saltLen)
	if _, randomErr := rand.Read(salt); randomErr != nil {
		return "", randomErr
	}
	wrapped, nonce, err := aeadSeal(rootKeyKEK(code, salt), m.smk, []byte(rootKeyAAD))
	if err != nil {
		return "", err
	}
	if err := replaceRootKeys(m.store, apigen.RootKey{SmkVersion: m.version, WrappedSmk: wrapped, Nonce: nonce, KdfSalt: salt}, author); err != nil {
		return "", err
	}
	return code, nil
}

// Unlock recovers a locked store using the root key, then re-establishes a
// fresh local machine key (and machine keyslot) so subsequent boots are
// unattended again.
func (m *Manager) Unlock(code string, author apigen.Author) error {
	return m.unlock(code, func(uint64) apigen.Author { return author })
}

func (m *Manager) UnlockAsRootKey(code string) error {
	return m.unlock(code, apigen.RootKeyAuthor)
}

func (m *Manager) unlock(code string, author func(rootKeyID uint64) apigen.Author) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	id, smk, version, err := openRootKey(m.q, code)
	if err != nil {
		return err
	}
	if err := m.rewriteMachineSlot(smk, version, author(id)); err != nil {
		return err
	}
	m.setKeyLocked(smk, version)
	slog.InfoContext(m.ctx, "secrets store unlocked with the root key; machine key re-established")
	return nil
}

func (m *Manager) initFirstRun() error {
	smk := make([]byte, keyLen)
	if _, err := rand.Read(smk); err != nil {
		return err
	}
	if err := m.rewriteMachineSlot(smk, 1, m.store.Self()); err != nil {
		return err
	}
	m.setKeyLocked(smk, 1)
	return nil
}

func (m *Manager) rewriteMachineSlot(smk []byte, version uint32, author apigen.Author) error {
	machineKey, err := m.machineKey.Establish()
	if err != nil {
		return err
	}
	wrapped, nonce, err := aeadSeal(machineKey, smk, []byte(machineSlotAAD))
	if err != nil {
		return err
	}
	return writeKeyslot(m.store, Keyslot{
		NodeID:     m.nodeID,
		SMKVersion: version,
		WrappedSMK: wrapped,
		Nonce:      nonce,
	}, author)
}

func (m *Manager) unlockWithMachineKey(slots []Keyslot) error {
	machineKey, err := m.machineKey.Load()
	if err != nil {
		return err
	}
	slot, ok := findSlot(slots, m.nodeID)
	if !ok {
		return errors.New("no machine keyslot")
	}
	smk, err := aeadOpen(machineKey, slot.WrappedSMK, slot.Nonce, []byte(machineSlotAAD))
	if err != nil {
		return fmt.Errorf("unwrapping SMK: %w", err)
	}
	m.setKeyLocked(smk, slot.SMKVersion)
	return nil
}

func aeadSeal(key, plaintext, aad []byte) (ciphertext, nonce []byte, err error) {
	return machinekey.Seal(key, plaintext, aad)
}

func aeadOpen(key, ciphertext, nonce, aad []byte) ([]byte, error) {
	return machinekey.Open(key, ciphertext, nonce, aad)
}

// secretAAD binds a ciphertext to its secret's stable identity id, which is
// known before the row is inserted, so renames, moves, and later versions
// never re-encrypt, while a ciphertext cannot be moved to another secret.
func secretAAD(secretID uint64) []byte {
	return []byte(fmt.Sprintf("opendeploy-secret:s%d", secretID))
}

func generateRootKey() (string, error) {
	raw := make([]byte, rootKeyEntropyBytes)
	if _, err := rand.Read(raw); err != nil {
		return "", err
	}
	enc := base32.StdEncoding.WithPadding(base32.NoPadding).EncodeToString(raw)
	return groupCode(enc), nil
}

func groupCode(s string) string {
	var b strings.Builder
	for i, c := range s {
		if i > 0 && i%5 == 0 {
			b.WriteByte('-')
		}
		b.WriteRune(c)
	}
	return b.String()
}

func normalizeCode(s string) string {
	s = strings.ToUpper(strings.TrimSpace(s))
	s = strings.ReplaceAll(s, "-", "")
	s = strings.ReplaceAll(s, " ", "")
	return s
}

func findSlot(slots []Keyslot, nodeID uint64) (Keyslot, bool) {
	for _, s := range slots {
		if s.NodeID == nodeID {
			return s, true
		}
	}
	return Keyslot{}, false
}

func (r Record) ref() apigen.ValueRef {
	return apigen.ValueRef{ID: r.SecretID, Version: r.Version}
}

// Ref is the value reference that pins this secret value.
func (m Meta) Ref() apigen.ValueRef {
	return apigen.ValueRef{ID: m.SecretID, Version: m.Version}
}

func (r Record) meta() Meta {
	return Meta{
		SecretID:  r.SecretID,
		Key:       r.Key,
		Version:   r.Version,
		SpaceID:   r.SpaceID,
		CreatedAt: time.UnixMilli(r.CreatedAt),
	}
}
