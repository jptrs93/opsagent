// Package secrets implements opendeploy's primary-only secrets store.
//
// Design: envelope encryption with a small key hierarchy.
//
//   - A single 32-byte Secrets Master Key (SMK) encrypts every secret value
//     (XChaCha20-Poly1305, with the owning secret's stable id bound as
//     associated data so a ciphertext cannot be moved to a different secret —
//     and renames, moves, and new versions never re-encrypt older rows).
//   - The SMK is never stored in the clear. It is stored wrapped, once per
//     "keyslot", in the secret_keyslots event log: one MACHINE slot per node
//     (the SMK sealed under a random key kept in {dataDir}/machine.key, 0600,
//     for unattended boot) and the optional RECOVERY slot (the SMK sealed
//     under an Argon2id-derived key from a break-glass recovery code).
//
// The machine key lives outside the database and outside backups, so a leaked
// DB/backup is useless without either the on-box machine.key or the recovery
// code. Recovery on a fresh machine: restore the DB backup, then Unlock with
// the recovery code — this re-derives the SMK and writes a new machine.key.
//
// OpenDeploy's own key material (cluster and workload CAs, the web UI CA and
// bundle, the ACME account key) lives in the same event log as user secrets,
// in space 0. Nothing user-facing can list, reveal, or reference a space 0
// value; the authz layer refuses it before any grant is consulted.
//
// The secret_keyslots and secret_event_log tables are PRIMARY-ONLY: the
// cluster feeder never replicates them (it only ships deployment
// plain values/status), so secrets never reach a secondary's database.
package secrets

import (
	"context"
	"crypto/rand"
	"encoding/base32"
	"errors"
	"fmt"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"log/slog"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"golang.org/x/crypto/argon2"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/machinekey"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type slotKind uint8

const (
	slotMachine slotKind = iota + 1
	slotRecovery
)

const (
	TLSCertPEMSecretName = "opendeploy.tls.pem"

	keyLen               = machinekey.KeyLen // 32
	saltLen              = 16
	recoveryEntropyBytes = 32 // 256 bits -> 52 base32 chars

	// Argon2id parameters for deriving a KEK from the recovery code. Tuned for
	// an interactive break-glass operation, not a hot path.
	argon2Time    = 3
	argon2Memory  = 64 * 1024 // 64 MiB
	argon2Threads = 4
)

// ErrLocked is returned by write/read operations when the SMK is not loaded
// (the store is locked and awaiting a recovery unlock).
var ErrLocked = errors.New("secrets store is locked")

var ErrNoRecoveryCode = errors.New("no recovery code configured")

var ErrInvalidRecoveryCode = errors.New("invalid recovery code")

var ErrNotFound = errors.New("secret not found")

// ErrReservedName is returned when a user-facing API names an internal
// secret of space 0.
var ErrReservedName = errors.New("secret name is reserved for internal use")

// ErrNotNodeDependent is returned when a node asks for a secret that is not
// a dependent of its projection.
var ErrNotNodeDependent = errors.New("secret is not a dependent of the node's projection")

// InternalPrefix is reserved in space 0 for the secrets the primary writes.
// legacyInternalPrefix and legacyAcmeAccountKey named them before the rename
// at Open and stay reserved, so that the rename never takes a secret an admin
// wrote.
const (
	InternalPrefix       = "internal."
	legacyInternalPrefix = "opendeploy."
	legacyAcmeAccountKey = "acme_account_key"
)

// LegacyAcmeAccount is the ACME account key of a primary that obtained
// certificates itself. It exists until those certificates are carried over.
const LegacyAcmeAccount = InternalPrefix + legacyAcmeAccountKey

// IsInternal reports whether a secret is one of the primary's own: a secret
// of space 0 whose name is under the reserved prefix. No user writes or
// reveals one. Every other secret of space 0 is a cluster admin's.
func IsInternal(spaceID uint64, name string) bool {
	return spaceID == systemSpaceID && (strings.HasPrefix(name, InternalPrefix) || strings.HasPrefix(name, legacyInternalPrefix) || name == legacyAcmeAccountKey)
}

// Keyslot is a wrapped copy of the SMK as persisted in secret_keyslots. ID is
// the keyslot entity id, 0 before the slot is first written.
type Keyslot struct {
	ID         uint64
	Kind       slotKind
	NodeID     uint64 // machine slots: the node whose machine key wraps it; 0 for the recovery slot
	SMKVersion uint32
	WrappedSMK []byte
	Nonce      []byte
	KDFSalt    []byte // recovery slot only; nil for the machine slot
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
	Author     int64
}

// Meta describes a secret version WITHOUT its value.
type Meta struct {
	SecretID  uint64
	Key       string
	Version   uint32
	SpaceID   uint64
	CreatedAt time.Time
	Author    int64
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

// Manager owns the in-memory SMK and a cache of encrypted version records. It
// is safe for concurrent use.
//
// The machine keyslot always holds AEAD(SMK, KEK) regardless of which
// machinekey.Provider supplied the KEK, so Phase 3 (TPM sealing) plugs in
// without touching the DB format. See docs/engineering/secrets.md.
type Manager struct {
	// ctx is the component root logging context, tagged at construction.
	ctx        context.Context
	store      *state.Service
	q          *pq.Queries
	nodeID     uint64
	machineKey machinekey.Provider

	mu      sync.RWMutex
	smk     []byte // nil => locked
	version uint32
	cache   map[apigen.ValueRef]Record // (secret id, value version) -> immutable version row (ciphertext)
}

// Initialize creates the secrets master key and local machine key for a new
// primary. Open deliberately does not perform this state transition.
func Initialize(dataDir string, store *state.Service) (*Manager, error) {
	m := newManager(dataDir, store)
	if slots := listKeyslots(m.q); len(slots) != 0 {
		return nil, fmt.Errorf("secrets store is already initialized")
	}
	if err := m.initFirstRun(); err != nil {
		return nil, fmt.Errorf("initializing secrets store: %w", err)
	}
	slog.InfoContext(m.ctx, "secrets store initialized")
	slog.WarnContext(m.ctx, "secrets recovery code not configured — generate one so secrets can be recovered if this machine is lost")
	return m, nil
}

// Open loads an initialized secrets store. A missing/invalid machine.key leaves
// the store locked so it can be recovered with a configured recovery code.
func Open(dataDir string, store *state.Service) (*Manager, error) {
	m := newManager(dataDir, store)
	if err := renameLegacyInternal(store); err != nil {
		return nil, fmt.Errorf("renaming internal secrets: %w", err)
	}
	for _, r := range ListVersionRecords(m.q) {
		m.cacheLocked(r)
	}

	slots := listKeyslots(m.q)
	if _, ok := findSlot(slots, slotMachine, m.nodeID); !ok {
		if len(slots) == 0 {
			return nil, fmt.Errorf("secrets store is not initialized")
		}
		slog.WarnContext(m.ctx, "secrets store has no machine keyslot for this node; locked until recovery unlock")
		return m, nil
	}

	if err := m.unlockWithMachineKey(slots); err != nil {
		slog.WarnContext(m.ctx, "secrets store locked: could not unlock with machine key; use the recovery code to unlock", "err", err)
		return m, nil
	}
	slog.InfoContext(m.ctx, "secrets store unlocked")
	if _, ok := findSlot(slots, slotRecovery, 0); !ok {
		slog.WarnContext(m.ctx, "secrets recovery code not configured — generate one so secrets can be recovered if this machine is lost")
	}
	return m, nil
}

func newManager(dataDir string, store *state.Service) *Manager {
	nodeID, err := nodes.PrimaryNodeID(store.Queries())
	if err != nil {
		nodeID = 0
	}
	return &Manager{
		ctx:        logu.AddTag(context.Background(), "Secrets"),
		store:      store,
		q:          store.Queries(),
		nodeID:     nodeID,
		machineKey: &machinekey.File{Path: filepath.Join(dataDir, machinekey.FileName)},
		cache:      make(map[apigen.ValueRef]Record),
	}
}

func (m *Manager) cacheLocked(rec Record) {
	m.cache[rec.ref()] = rec
}

// openRecordLocked decrypts one cached version row. Caller must hold m.mu
// (read) with m.smk set.
func (m *Manager) openRecordLocked(rec Record) ([]byte, error) {
	return aeadOpen(m.smk, rec.Ciphertext, rec.Nonce, secretAAD(rec.SecretID))
}

// RevealByRef returns the decrypted value of a single secret value on
// explicit request. ErrLocked when the store is locked, ErrNotFound when no
// such value exists. The space of the secret plays no part: the caller's
// path has decided that the reference may be read.
func (m *Manager) RevealByRef(ref apigen.ValueRef) ([]byte, error) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	if m.smk == nil {
		return nil, ErrLocked
	}
	rec, ok := m.cache[ref]
	if !ok {
		return nil, ErrNotFound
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
		rec, ok := m.cache[ref]
		if !ok {
			return nil, fmt.Errorf("%w: %s", ErrNotFound, ref)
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
	m.mu.RLock()
	defer m.mu.RUnlock()
	rec, ok := m.cache[ref]
	if !ok {
		return Meta{}, false
	}
	return rec.meta(), true
}

// LatestMetaByName returns the newest version's metadata for the named secret
// in the root of the default space.
func (m *Manager) LatestMetaByName(name string) (Meta, bool) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	rec, ok := m.latestRecordByNameLocked(defaultUserSpaceID, name)
	if !ok {
		return Meta{}, false
	}
	return rec.meta(), true
}

func (m *Manager) latestRecordByNameLocked(spaceID uint64, name string) (Record, bool) {
	var best Record
	found := false
	for _, rec := range m.cache {
		if rec.Key != name || rec.SpaceID != spaceID {
			continue
		}
		if !found || rec.Version > best.Version {
			best = rec
			found = true
		}
	}
	return best, found
}

// Create creates a new secret with its first version in directoryID (0 = the
// space root) of spaceID (0 = the default space). value is encrypted under the
// SMK before it touches disk. Returns the version's metadata (never its value).
func (m *Manager) Create(name string, value []byte, author int64, spaceID, directoryID uint64) (Meta, error) {
	return m.createLocked(name, value, author, spaceID, directoryID)
}

func (m *Manager) createLocked(name string, value []byte, author int64, spaceID, directoryID uint64) (Meta, error) {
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
func (m *Manager) CreateInSystemSpace(name string, value []byte, author int64) (Meta, error) {
	name = strings.TrimSpace(name)
	if name == "" {
		return Meta{}, errors.New("secret name is required")
	}
	if IsInternal(systemSpaceID, name) {
		return Meta{}, ErrReservedName
	}
	return m.createInSpace(name, value, author, systemSpaceID, 0)
}

func (m *Manager) createInSpace(name string, value []byte, author int64, spaceID, directoryID uint64) (Meta, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.smk == nil {
		return Meta{}, ErrLocked
	}
	rec, err := CreateWithVersion(m.store, name, spaceID, directoryID, author, m.sealFuncLocked(value))
	if err != nil {
		return Meta{}, err
	}
	m.cacheLocked(rec)
	return rec.meta(), nil
}

// SetByName creates the secret in the root of the default space, or appends a
// version if the name already exists there. Used by install/restore flows that
// provision well-known secrets; interactive callers go through Create/Set with
// explicit ids.
func (m *Manager) SetByName(name string, value []byte, author int64) (Meta, error) {
	name = strings.TrimSpace(name)
	if id, ok := IDByName(m.q, defaultUserSpaceID, name); ok {
		return m.SetWithDeploymentUpdates(id, value, author, false, nil, nil)
	}
	return m.createLocked(name, value, author, 0, 0)
}

// SetWithDeploymentUpdates appends an immutable secret version and optionally
// rolls the caller-asserted deployment references to the new row atomically.
func (m *Manager) SetWithDeploymentUpdates(secretID uint64, value []byte, author int64, updateDeployments bool, deployments []apigen.DeploymentExpectedSeq, onCommit func(Meta)) (Meta, error) {
	if secretID == 0 {
		return Meta{}, ErrNotFound
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.smk == nil {
		return Meta{}, ErrLocked
	}
	rec, _, err := appendVersionWithDeploymentUpdates(m.store, secretID, author, m.sealFuncLocked(value), updateDeployments, deployments, func(committed Record) {
		m.cacheLocked(committed)
		if onCommit != nil {
			onCommit(committed.meta())
		}
	})
	if err != nil {
		return Meta{}, err
	}
	return rec.meta(), nil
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

// SetInternal creates or appends a version of an internal secret in the root
// of space 0, authored by the system.
func (m *Manager) SetInternal(name string, value []byte) error {
	_, err := m.SetInternalWith(name, value, InternalWrite{})
	return err
}

// SetInternalWith is SetInternal with a write of the caller's in the same
// commit.
func (m *Manager) SetInternalWith(name string, value []byte, w InternalWrite) (Meta, error) {
	name = strings.TrimSpace(name)
	if !strings.HasPrefix(name, InternalPrefix) {
		return Meta{}, fmt.Errorf("internal secret name %q is not under %s", name, InternalPrefix)
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.smk == nil {
		return Meta{}, ErrLocked
	}
	rec, err := setInternal(m.store, name, m.sealFuncLocked(value), w)
	if err != nil {
		return Meta{}, err
	}
	m.cacheLocked(rec)
	return rec.meta(), nil
}

// DeleteInternalWith deletes an internal secret with all its versions, when
// it exists, and runs a write of the caller's in the same commit.
func (m *Manager) DeleteInternalWith(name string, w InternalWrite) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	id, err := deleteInternal(m.store, name, w)
	if err != nil {
		return err
	}
	for ref, rec := range m.cache {
		if rec.SecretID == id {
			delete(m.cache, ref)
		}
	}
	return nil
}

// Rename renames the stable secret identity. The AAD binds the identity id,
// not the name, so no re-encryption happens.
func (m *Manager) Rename(secretID uint64, newName string) error {
	newName = strings.TrimSpace(newName)
	if newName == "" {
		return errors.New("secret name is required")
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.smk == nil {
		return ErrLocked
	}
	if err := renameSecret(m.store, secretID, newName, true); err != nil {
		return err
	}
	for ref, rec := range m.cache {
		if rec.SecretID == secretID {
			rec.Key = newName
			m.cache[ref] = rec
		}
	}
	slog.InfoContext(m.ctx, fmt.Sprintf("renamed secret %d to %s", secretID, newName))
	return nil
}

// Move moves a secret to directoryID (0 = the root) of another space. The
// AAD binds the secret id, so the clone is sealed again under its new id and
// a locked store refuses the move.
func (m *Manager) Move(move values.ValueMove, directoryID uint64) (*values.MovePlan, error) {
	if move.DestSpace == 0 {
		move.DestSpace = defaultUserSpaceID
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	var committed Record
	plan, err := moveSecret(m.store, move, directoryID, m.smk != nil, func(cur current, cloneID uint64) (SealedValue, error) {
		plaintext, err := m.openRecordLocked(recordOf(cur.SecretVersionJoined))
		if err != nil {
			return SealedValue{}, fmt.Errorf("decrypting secret %d: %w", cur.Secret.ID, err)
		}
		defer Zero(plaintext)
		return m.sealFuncLocked(plaintext)(cloneID)
	}, &committed)
	if err != nil || move.Preview {
		return plan, err
	}
	for ref, rec := range m.cache {
		if rec.SecretID == move.SourceID {
			delete(m.cache, ref)
		}
	}
	m.cacheLocked(committed)
	slog.InfoContext(m.ctx, fmt.Sprintf("moved secret %d to space %d as secret %d", move.SourceID, move.DestSpace, committed.SecretID))
	return plan, nil
}

// RevealInternal decrypts the current value of an OpenDeploy-managed secret in
// space 0. It requires the store to be unlocked.
func (m *Manager) RevealInternal(name string) ([]byte, error) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	if m.smk == nil {
		return nil, ErrLocked
	}
	rec, ok := m.latestRecordByNameLocked(systemSpaceID, name)
	if !ok {
		return nil, ErrNotFound
	}
	pt, err := m.openRecordLocked(rec)
	if err != nil {
		return nil, fmt.Errorf("decrypting internal secret %q: %w", name, err)
	}
	return pt, nil
}

// Delete removes a user secret with all its versions. Safe to call while
// locked (no decryption needed).
func (m *Manager) Delete(secretID uint64, inlockValidate func(*pq.Queries) error) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	if err := deleteSecret(m.store, secretID, inlockValidate); err != nil {
		return err
	}
	for ref, rec := range m.cache {
		if rec.SecretID == secretID {
			delete(m.cache, ref)
		}
	}
	return nil
}

// Forget drops a secret that a commit outside the manager deleted.
func (m *Manager) Forget(secretID uint64) {
	m.mu.Lock()
	defer m.mu.Unlock()
	for ref, rec := range m.cache {
		if rec.SecretID == secretID {
			delete(m.cache, ref)
		}
	}
}

func (m *Manager) Status() (unlocked, recoveryConfigured bool) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	unlocked = m.smk != nil
	_, recoveryConfigured = findSlot(listKeyslots(m.q), slotRecovery, 0)
	return
}

// GenerateRecoveryCode creates (or rotates) the recovery keyslot and returns
// the new break-glass code. The code is returned exactly once and is never
// stored — only its Argon2id-wrapped SMK is persisted.
func (m *Manager) GenerateRecoveryCode(author int64) (string, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.smk == nil {
		return "", ErrLocked
	}
	code, err := generateRecoveryCode()
	if err != nil {
		return "", err
	}
	salt := make([]byte, saltLen)
	if _, randomErr := rand.Read(salt); randomErr != nil {
		return "", randomErr
	}
	kek := argon2.IDKey([]byte(normalizeCode(code)), salt, argon2Time, argon2Memory, argon2Threads, keyLen)
	wrapped, nonce, err := aeadSeal(kek, m.smk, slotAAD(slotRecovery))
	if err != nil {
		return "", err
	}
	if err := writeKeyslot(m.store, Keyslot{
		Kind:       slotRecovery,
		SMKVersion: m.version,
		WrappedSMK: wrapped,
		Nonce:      nonce,
		KDFSalt:    salt,
	}, author); err != nil {
		return "", err
	}
	return code, nil
}

// Unlock recovers a locked store using the recovery code, then re-establishes a
// fresh local machine key (and machine keyslot) so subsequent boots are
// unattended again.
func (m *Manager) Unlock(code string, author int64) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	rec, ok := findSlot(listKeyslots(m.q), slotRecovery, 0)
	if !ok {
		return ErrNoRecoveryCode
	}
	kek := argon2.IDKey([]byte(normalizeCode(code)), rec.KDFSalt, argon2Time, argon2Memory, argon2Threads, keyLen)
	smk, err := aeadOpen(kek, rec.WrappedSMK, rec.Nonce, slotAAD(slotRecovery))
	if err != nil {
		return ErrInvalidRecoveryCode
	}
	if err := m.rewriteMachineSlot(smk, rec.SMKVersion, author); err != nil {
		return err
	}
	m.smk = smk
	m.version = rec.SMKVersion
	slog.InfoContext(m.ctx, "secrets store unlocked via recovery code; machine key re-established")
	return nil
}

func (m *Manager) initFirstRun() error {
	smk := make([]byte, keyLen)
	if _, err := rand.Read(smk); err != nil {
		return err
	}
	if err := m.rewriteMachineSlot(smk, 1, 0); err != nil {
		return err
	}
	m.smk = smk
	m.version = 1
	return nil
}

func (m *Manager) rewriteMachineSlot(smk []byte, version uint32, author int64) error {
	machineKey, err := m.machineKey.Establish()
	if err != nil {
		return err
	}
	wrapped, nonce, err := aeadSeal(machineKey, smk, slotAAD(slotMachine))
	if err != nil {
		return err
	}
	return writeKeyslot(m.store, Keyslot{
		Kind:       slotMachine,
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
	slot, ok := findSlot(slots, slotMachine, m.nodeID)
	if !ok {
		return errors.New("no machine keyslot")
	}
	smk, err := aeadOpen(machineKey, slot.WrappedSMK, slot.Nonce, slotAAD(slotMachine))
	if err != nil {
		return fmt.Errorf("unwrapping SMK: %w", err)
	}
	m.smk = smk
	m.version = slot.SMKVersion
	return nil
}

func aeadSeal(key, plaintext, aad []byte) (ciphertext, nonce []byte, err error) {
	return machinekey.Seal(key, plaintext, aad)
}

func aeadOpen(key, ciphertext, nonce, aad []byte) ([]byte, error) {
	return machinekey.Open(key, ciphertext, nonce, aad)
}

func slotAAD(kind slotKind) []byte {
	if kind == slotMachine {
		return []byte("opendeploy-keyslot:machine")
	}
	return []byte("opendeploy-keyslot:recovery")
}

// secretAAD binds a ciphertext to its secret's stable identity id, which is
// known before the row is inserted, so renames, moves, and later versions
// never re-encrypt, while a ciphertext cannot be moved to another secret.
func secretAAD(secretID uint64) []byte {
	return []byte(fmt.Sprintf("opendeploy-secret:s%d", secretID))
}

func generateRecoveryCode() (string, error) {
	raw := make([]byte, recoveryEntropyBytes)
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

func findSlot(slots []Keyslot, kind slotKind, nodeID uint64) (Keyslot, bool) {
	for _, s := range slots {
		if s.Kind == kind && s.NodeID == nodeID {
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
		Author:    r.Author,
	}
}
