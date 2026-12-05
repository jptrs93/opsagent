package secrets

import (
	"errors"
	"net/netip"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/machinekey"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func mustOpen(t *testing.T, dir string, store *state.Engine) *Manager {
	t.Helper()
	var mgr *Manager
	var err error
	if len(listKeyslots(store.Queries())) == 0 {
		mgr, err = Initialize(dir, store)
	} else {
		mgr, err = Open(dir, store)
	}
	if err != nil {
		t.Fatalf("Open: %v", err)
	}
	return mgr
}

func recordByRef(t *testing.T, store *state.Engine, ref apigen.ValueRef) Record {
	t.Helper()
	for _, r := range ListVersionRecords(store.Queries()) {
		if r.ref() == ref {
			return r
		}
	}
	t.Fatalf("secret version %s not found", ref)
	return Record{}
}

func versionAuthorship(t *testing.T, store *state.Engine, ref apigen.ValueRef) *apigen.WriteAuthorship {
	t.Helper()
	row, err := store.Queries().GetSecretVersion(t.Context(), ref)
	if err != nil {
		t.Fatalf("secret version %s: %v", ref, err)
	}
	return &row.Meta.Authorship
}

func TestOpenRejectsUninitializedStore(t *testing.T) {
	if _, err := Open(t.TempDir(), openTestStore(t)); err == nil {
		t.Fatal("Open succeeded for an uninitialized secrets store")
	}
}

func TestCreateResolveRoundTrip(t *testing.T) {
	dir := t.TempDir()
	store := openTestStore(t)
	mgr := mustOpen(t, dir, store)

	meta, err := mgr.Create("staging.db.password", []byte("hunter2"), apigen.UserAuthor(7), 0, 0)
	if err != nil {
		t.Fatalf("Create: %v", err)
	}
	if meta.SecretID == 0 || meta.Version != 1 {
		t.Fatalf("meta = %+v", meta)
	}
	if by := versionAuthorship(t, store, meta.Ref()); by.User() != 7 {
		t.Fatalf("version authored by %+v, want user 7", by)
	}
	got, err := mgr.RevealByRef(meta.Ref())
	if err != nil || string(got) != "hunter2" {
		t.Fatalf("RevealByRef = %q, %v; want hunter2", got, err)
	}
	if m, ok := mgr.MetaByRef(meta.Ref()); !ok || m.Key != "staging.db.password" || m.SecretID != meta.SecretID {
		t.Fatalf("MetaByRef = %+v, %v", m, ok)
	}
	info, err := os.Stat(filepath.Join(dir, machinekey.FileName))
	if err != nil {
		t.Fatalf("stat machine.key: %v", err)
	}
	if perm := info.Mode().Perm(); perm != 0o600 {
		t.Fatalf("machine.key perm = %o; want 600", perm)
	}
}

func TestReopenWithMachineKeyUnlocks(t *testing.T) {
	dir := t.TempDir()
	store := openTestStore(t)
	mgr := mustOpen(t, dir, store)
	meta, err := mgr.Create("k", []byte("v"), store.Self(), 0, 0)
	if err != nil {
		t.Fatalf("Create: %v", err)
	}
	mgr2 := mustOpen(t, dir, store)
	if unlocked, _ := mgr2.Status(); !unlocked {
		t.Fatal("expected reopened store to be unlocked")
	}
	if got, ok := resolveForTest(mgr2, meta.Ref()); !ok || got != "v" {
		t.Fatalf("Resolve after reopen = %q, %v", got, ok)
	}
}

func TestCiphertextAtRestNotPlaintext(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	meta, err := mgr.Create("k", []byte("super-secret-value"), store.Self(), 0, 0)
	if err != nil {
		t.Fatalf("Create: %v", err)
	}
	if string(recordByRef(t, store, meta.Ref()).Ciphertext) == "super-secret-value" {
		t.Fatal("value stored in plaintext")
	}
}

func TestAADBindingPreventsSwap(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	metaA, err := mgr.Create("a", []byte("value-a"), store.Self(), 0, 0)
	if err != nil {
		t.Fatalf("Create a: %v", err)
	}
	metaB, err := mgr.Create("b", []byte("value-b"), store.Self(), 0, 0)
	if err != nil {
		t.Fatalf("Create b: %v", err)
	}
	recA := recordByRef(t, store, metaA.Ref())
	if _, err := aeadOpen(mgr.smk, recA.Ciphertext, recA.Nonce, secretAAD(metaB.SecretID)); err == nil {
		t.Fatal("ciphertext of one secret opened under another secret's identity")
	}
	if pt, err := aeadOpen(mgr.smk, recA.Ciphertext, recA.Nonce, secretAAD(metaA.SecretID)); err != nil || string(pt) != "value-a" {
		t.Fatalf("own identity = %q, %v", pt, err)
	}
}

func TestRenameIsMetadataOnly(t *testing.T) {
	dir := t.TempDir()
	store := openTestStore(t)
	mgr := mustOpen(t, dir, store)
	first, err := mgr.Create("db.password", []byte("one"), store.Self(), 0, 0)
	if err != nil {
		t.Fatalf("Create: %v", err)
	}
	second, err := mgr.SetWithDeploymentUpdates(first.SecretID, []byte("two"), store.Self(), false, nil, nil)
	if err != nil {
		t.Fatalf("Set second: %v", err)
	}
	beforeCiphertext := string(recordByRef(t, store, first.Ref()).Ciphertext)
	if err := mgr.Rename(first.SecretID, "prod.db.password", store.Self()); err != nil {
		t.Fatalf("Rename: %v", err)
	}
	if got := string(recordByRef(t, store, first.Ref()).Ciphertext); got != beforeCiphertext {
		t.Fatal("rename re-encrypted a version; the id-bound AAD makes that unnecessary")
	}
	if got, ok := resolveForTest(mgr, first.Ref()); !ok || got != "one" {
		t.Fatalf("Resolve first after rename = %q, %v; want one, true", got, ok)
	}
	if got, ok := resolveForTest(mgr, second.Ref()); !ok || got != "two" {
		t.Fatalf("Resolve second after rename = %q, %v; want two, true", got, ok)
	}
	mgr2 := mustOpen(t, dir, store)
	if got, ok := resolveForTest(mgr2, first.Ref()); !ok || got != "one" {
		t.Fatalf("Resolve first after reopen = %q, %v; want one, true", got, ok)
	}
	if m, ok := mgr2.MetaByRef(second.Ref()); !ok || m.Key != "prod.db.password" || m.Ref() != second.Ref() {
		t.Fatalf("MetaByRef after reopen = %+v, %v", m, ok)
	}
}

func TestInternalSecretsLiveInSpaceZeroUnderTheirPrefix(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)

	if err := mgr.SetInternal("internal.cluster.ca.key", []byte("ca-key")); err != nil {
		t.Fatalf("SetInternal: %v", err)
	}
	if err := mgr.SetInternal("cluster.ca.key", []byte("ca-key")); err == nil {
		t.Fatal("SetInternal wrote a name outside the internal prefix")
	}
	records := ListVersionRecords(store.Queries())
	if len(records) != 1 || records[0].SpaceID != 0 || records[0].Key != "internal.cluster.ca.key" {
		t.Fatalf("internal secret rows = %+v, want one space 0 row", records)
	}
	if by := versionAuthorship(t, store, records[0].ref()); by.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || by.Author != store.Self().ID {
		t.Fatalf("internal secret authored by %+v, want the primary", by)
	}
	ref := apigen.ValueRef{ID: records[0].SecretID, Version: 1}
	if m, ok := mgr.MetaByRef(ref); !ok || !laws.SecretIsInternal(m.SpaceID, m.Key) {
		t.Fatalf("MetaByRef = %+v, %v; want the internal secret, which each path then refuses by its name", m, ok)
	}
	got, err := mgr.RevealInternal("internal.cluster.ca.key")
	if err != nil || string(got) != "ca-key" {
		t.Fatalf("RevealInternal = %q, %v; want ca-key, nil", got, err)
	}
	if err := mgr.SetInternal("internal.cluster.ca.key", []byte("ca-key-2")); err != nil {
		t.Fatalf("SetInternal again: %v", err)
	}
	if got, err := mgr.RevealInternal("internal.cluster.ca.key"); err != nil || string(got) != "ca-key-2" {
		t.Fatalf("RevealInternal after second write = %q, %v", got, err)
	}
	if records := ListVersionRecords(store.Queries()); len(records) != 2 {
		t.Fatalf("second SetInternal did not append a version: %+v", records)
	}

	if _, err := mgr.CreateInSystemSpace("internal.mine", []byte("user"), apigen.UserAuthor(1)); err != laws.ErrSecretReservedName {
		t.Fatalf("CreateInSystemSpace of a name under the internal prefix err = %v; want laws.ErrSecretReservedName", err)
	}
	admin, err := mgr.CreateInSystemSpace("bucket.key", []byte("k"), apigen.UserAuthor(1))
	if err != nil || admin.SpaceID != 0 || laws.SecretIsInternal(admin.SpaceID, admin.Key) {
		t.Fatalf("CreateInSystemSpace = %+v, %v; want an admin's secret in space 0", admin, err)
	}
	if got, err := mgr.RevealByRef(admin.Ref()); err != nil || string(got) != "k" {
		t.Fatalf("RevealByRef of an admin's space 0 secret = %q, %v", got, err)
	}
	if err := mgr.Rename(admin.SecretID, "internal.bucket.key", apigen.UserAuthor(1)); err != laws.ErrSecretReservedName {
		t.Fatalf("renaming an admin's secret into the internal prefix err = %v; want laws.ErrSecretReservedName", err)
	}
	if err := mgr.Rename(admin.SecretID, "bucket.key.2", apigen.UserAuthor(1)); err != nil {
		t.Fatalf("renaming an admin's secret: %v", err)
	}
	if _, err := mgr.Create("internal.mine", []byte("user"), store.Self(), 0, 0); err != nil {
		t.Fatalf("Create under the internal prefix in a user space err = %v; the prefix is reserved in space 0 alone", err)
	}
}

func TestRevealInternalLoadsFromStoreAfterReopen(t *testing.T) {
	dir := t.TempDir()
	store := openTestStore(t)
	mgr := mustOpen(t, dir, store)
	if err := mgr.SetInternal("internal.cluster.primary.key", []byte("primary-key")); err != nil {
		t.Fatalf("SetInternal: %v", err)
	}
	mgr2 := mustOpen(t, dir, store)
	got, err := mgr2.RevealInternal("internal.cluster.primary.key")
	if err != nil || string(got) != "primary-key" {
		t.Fatalf("RevealInternal after reopen = %q, %v; want primary-key, nil", got, err)
	}
}

func TestRecoveryUnlockOnFreshMachine(t *testing.T) {
	dir := t.TempDir()
	store := openTestStore(t)
	mgr := mustOpen(t, dir, store)
	meta, err := mgr.Create("k", []byte("v"), store.Self(), 0, 0)
	if err != nil {
		t.Fatalf("Create: %v", err)
	}
	code, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatalf("RotateRootKey: %v", err)
	}
	if _, rc := mgr.Status(); !rc {
		t.Fatal("recovery should be configured")
	}
	freshDir := t.TempDir()
	mgr2 := mustOpen(t, freshDir, store)
	if unlocked, _ := mgr2.Status(); unlocked {
		t.Fatal("fresh machine without machine.key should be locked")
	}
	if _, ok := resolveForTest(mgr2, meta.Ref()); ok {
		t.Fatal("locked store must not resolve secrets")
	}
	if _, err := mgr2.Create("x", []byte("y"), store.Self(), 0, 0); err == nil {
		t.Fatal("locked store must reject Create")
	}
	if err := mgr2.Rename(meta.SecretID, "renamed", store.Self()); err != ErrLocked {
		t.Fatalf("locked store rename err = %v; want ErrLocked", err)
	}
	if err := mgr2.Unlock("AAAAA-BBBBB-CCCCC", store.Self()); err == nil {
		t.Fatal("expected a wrong root key to fail")
	}
	if err := mgr2.Unlock(code, store.Self()); err != nil {
		t.Fatalf("Unlock: %v", err)
	}
	if got, ok := resolveForTest(mgr2, meta.Ref()); !ok || got != "v" {
		t.Fatalf("Resolve after recovery = %q, %v", got, ok)
	}
	if _, err := os.Stat(filepath.Join(freshDir, machinekey.FileName)); err != nil {
		t.Fatalf("machine.key not re-established: %v", err)
	}
	mgr3 := mustOpen(t, freshDir, store)
	if unlocked, _ := mgr3.Status(); !unlocked {
		t.Fatal("expected unattended unlock after recovery")
	}
}

func TestCodeFormattingTolerated(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	_, _ = mgr.Create("k", []byte("v"), store.Self(), 0, 0)
	code, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatalf("RotateRootKey: %v", err)
	}
	mgr2 := mustOpen(t, t.TempDir(), store)
	munged := normalizeCode(code)
	spaced := ""
	for i, c := range munged {
		if i > 0 && i%4 == 0 {
			spaced += " "
		}
		spaced += string(c)
	}
	if err := mgr2.Unlock(toLower(spaced), store.Self()); err != nil {
		t.Fatalf("Unlock with reformatted code: %v", err)
	}
}

func toLower(s string) string {
	b := []byte(s)
	for i, c := range b {
		if c >= 'A' && c <= 'Z' {
			b[i] = c + 32
		}
	}
	return string(b)
}

// The root key is the code of the recovery keyslot. One that no user made,
// the installer's, is due a rotation; one a user made is not.
func TestRootKeyIsVerifiedAndDueARotationUntilAUserMakesOne(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	if err := mgr.VerifyRootKey("anything"); !errors.Is(err, ErrNoRootKey) {
		t.Fatalf("with no root key err = %v, want ErrNoRootKey", err)
	}
	if mgr.RootKeyRotationDue() {
		t.Fatal("a rotation is due with no root key")
	}
	installed, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatalf("RotateRootKey: %v", err)
	}
	if !mgr.RootKeyRotationDue() {
		t.Fatal("the root key the primary made is not due a rotation")
	}
	if err := mgr.VerifyRootKey(strings.ToLower(installed)); err != nil {
		t.Fatalf("the root key does not verify: %v", err)
	}
	if err := mgr.VerifyRootKey(installed + "A"); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("a wrong root key err = %v, want ErrInvalidRootKey", err)
	}
	rotated, err := mgr.RotateRootKey(apigen.UserAuthor(7))
	if err != nil {
		t.Fatalf("RotateRootKey by a user: %v", err)
	}
	if mgr.RootKeyRotationDue() {
		t.Fatal("the root key a user made is due a rotation")
	}
	if err := mgr.VerifyRootKey(installed); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("the replaced root key err = %v, want ErrInvalidRootKey", err)
	}
	if err := mgr.VerifyRootKey(rotated); err != nil {
		t.Fatalf("the new root key does not verify: %v", err)
	}
	if _, err := mgr.RotateRootKey(apigen.RootKeyAuthor()); err != nil {
		t.Fatal(err)
	}
	if !mgr.RootKeyRotationDue() {
		t.Fatal("a root key made on the host is not due a rotation")
	}
}

func TestKeyslotsAreNodeKeyedEvents(t *testing.T) {
	dir := t.TempDir()
	store := statetest.Open(filepath.Join(dir, "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	primary := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	mgr, err := Initialize(dir, store)
	if err != nil {
		t.Fatalf("Initialize: %v", err)
	}
	slots := listKeyslots(store.Queries())
	machine, ok := findSlot(slots, slotMachine, primary.ID)
	if !ok || len(slots) != 1 {
		t.Fatalf("after Initialize slots = %+v; want one machine slot for node %d", slots, primary.ID)
	}
	if machine.NodeID != primary.ID || machine.KDFSalt != nil {
		t.Fatalf("machine slot = %+v", machine)
	}
	if _, err := mgr.RotateRootKey(apigen.UserAuthor(7)); err != nil {
		t.Fatalf("RotateRootKey: %v", err)
	}
	if _, err := mgr.RotateRootKey(apigen.UserAuthor(7)); err != nil {
		t.Fatalf("RotateRootKey again: %v", err)
	}
	recovery, ok := findSlot(listKeyslots(store.Queries()), slotRecovery, 0)
	if !ok {
		t.Fatal("recovery slot missing")
	}
	raw := sqlitedb.MustOpen(filepath.Join(dir, "primary.db"))
	defer raw.Close()
	recoverySlot := recovery.ID
	var rows int
	if err := raw.QueryRow(`SELECT COUNT(*) FROM core_write_event_mutations m JOIN core_write_events e ON e.write_seq = m.write_seq WHERE m.entity_type = ? AND m.entity_id = ? AND e.author_kind = 1 AND e.author = 7`,
		int64(apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT), recoverySlot).Scan(&rows); err != nil || rows != 2 {
		t.Fatalf("recovery slot writes authored by user 7 = %d, %v; want 2 (create then update)", rows, err)
	}
	var types string
	if err := raw.QueryRow(`SELECT group_concat(kind, ',') FROM (SELECT kind FROM core_write_event_mutations WHERE entity_type = ? AND entity_id = ? ORDER BY write_seq)`,
		int64(apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT), recoverySlot).Scan(&types); err != nil || types != "1,2" {
		t.Fatalf("recovery slot write kinds = %q, %v; want 1,2", types, err)
	}
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		deletes, err := q.NodeSecretKeyslotDeletes(t.Context(), primary.ID)
		if err != nil {
			return err
		}
		b.Apply(t.Context(), deletes...)
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if _, ok := findSlot(listKeyslots(store.Queries()), slotMachine, primary.ID); ok {
		t.Fatal("machine slot still live after delete event")
	}
	if _, err := Open(dir, store); err != nil {
		t.Fatalf("Open: %v", err)
	}
}

func resolveForTest(m *Manager, ref apigen.ValueRef) (string, bool) {
	value, err := m.RevealByRef(ref)
	return string(value), err == nil
}
