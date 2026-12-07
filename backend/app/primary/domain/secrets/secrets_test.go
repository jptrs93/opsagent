package secrets

import (
	"bytes"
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
	if !initialized(store.Queries()) {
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
	if _, err := statetest.StateSecretValue(store, store.Self(), apigen.Secret{ID: first.SecretID}, []byte("two")); err != nil {
		t.Fatalf("Set second: %v", err)
	}
	second := apigen.ValueRef{ID: first.SecretID, Version: 2}
	beforeCiphertext := string(recordByRef(t, store, first.Ref()).Ciphertext)
	if err := rename(store, first.SecretID, "prod.db.password", store.Self()); err != nil {
		t.Fatalf("Rename: %v", err)
	}
	if got := string(recordByRef(t, store, first.Ref()).Ciphertext); got != beforeCiphertext {
		t.Fatal("rename re-encrypted a version; the id-bound AAD makes that unnecessary")
	}
	if got, ok := resolveForTest(mgr, first.Ref()); !ok || got != "one" {
		t.Fatalf("Resolve first after rename = %q, %v; want one, true", got, ok)
	}
	if got, ok := resolveForTest(mgr, second); !ok || got != "two" {
		t.Fatalf("Resolve second after rename = %q, %v; want two, true", got, ok)
	}
	mgr2 := mustOpen(t, dir, store)
	if got, ok := resolveForTest(mgr2, first.Ref()); !ok || got != "one" {
		t.Fatalf("Resolve first after reopen = %q, %v; want one, true", got, ok)
	}
	if m, ok := mgr2.MetaByRef(second); !ok || m.Key != "prod.db.password" || m.Ref() != second {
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

func TestRootKeyUnlocksOnAFreshMachine(t *testing.T) {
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
		t.Fatal("the root key should be configured")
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
	if _, err := mgr2.SetByName("x", []byte("y")); err != ErrLocked {
		t.Fatalf("locked store SetByName err = %v; want ErrLocked", err)
	}
	if err := mgr2.Unlock("AAAAA-BBBBB-CCCCC", store.Self()); err == nil {
		t.Fatal("expected a wrong root key to fail")
	}
	if err := mgr2.Unlock(code, store.Self()); err != nil {
		t.Fatalf("Unlock: %v", err)
	}
	if got, ok := resolveForTest(mgr2, meta.Ref()); !ok || got != "v" {
		t.Fatalf("Resolve after the unlock = %q, %v", got, ok)
	}
	if _, err := os.Stat(filepath.Join(freshDir, machinekey.FileName)); err != nil {
		t.Fatalf("machine.key not re-established: %v", err)
	}
	mgr3 := mustOpen(t, freshDir, store)
	if unlocked, _ := mgr3.Status(); !unlocked {
		t.Fatal("expected unattended unlock after the unlock with the root key")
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

func TestRootKeyIsVerifiedAndDueARotationUntilAUserMakesOne(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	if _, err := mgr.VerifyRootKey("anything"); !errors.Is(err, ErrNoRootKey) {
		t.Fatalf("with no root key err = %v, want ErrNoRootKey", err)
	}
	if mgr.RootKeyRotationDue() {
		t.Fatal("a rotation is due with no root key")
	}
	if _, configured := mgr.Status(); configured {
		t.Fatal("a root key is configured before one is made")
	}
	installed, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatalf("RotateRootKey: %v", err)
	}
	if !mgr.RootKeyRotationDue() {
		t.Fatal("the root key the primary made is not due a rotation")
	}
	first, err := mgr.VerifyRootKey(strings.ToLower(installed))
	if err != nil || first == 0 {
		t.Fatalf("the root key verifies as RootKey %d, %v", first, err)
	}
	if _, err := mgr.VerifyRootKey(installed + "A"); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("a wrong root key err = %v, want ErrInvalidRootKey", err)
	}
	rotated, err := mgr.RotateRootKey(apigen.UserAuthor(7))
	if err != nil {
		t.Fatalf("RotateRootKey by a user: %v", err)
	}
	if mgr.RootKeyRotationDue() {
		t.Fatal("the root key a user made is due a rotation")
	}
	if _, err := mgr.VerifyRootKey(installed); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("the replaced root key err = %v, want ErrInvalidRootKey", err)
	}
	second, err := mgr.VerifyRootKey(rotated)
	if err != nil || second == first {
		t.Fatalf("the new root key verifies as RootKey %d, %v; the one before it was %d", second, err, first)
	}
	if _, err := mgr.RotateRootKey(store.Self()); err != nil {
		t.Fatal(err)
	}
	if !mgr.RootKeyRotationDue() {
		t.Fatal("a root key made on the host is not due a rotation")
	}
}

func rootKeys(t *testing.T, store *state.Engine) []pq.RootKeyRow {
	t.Helper()
	rows, err := store.Queries().ListRootKeys(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	return rows
}

func TestARotationRevokesTheRootKeyBeforeIt(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	old, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatal(err)
	}
	before := rootKeys(t, store)
	if len(before) != 1 || before[0].Key.RevokedAt.Present {
		t.Fatalf("after the first rotation the root keys are %+v, want one that is not revoked", before)
	}
	next, err := mgr.RotateRootKey(apigen.UserAuthor(7))
	if err != nil {
		t.Fatal(err)
	}
	after := rootKeys(t, store)
	if len(after) != 2 || !after[0].Key.RevokedAt.Present || after[1].Key.RevokedAt.Present {
		t.Fatalf("after the second rotation the root keys are %+v, want the first revoked and the second not", after)
	}
	revoked := after[0]
	if !bytes.Equal(revoked.Key.WrappedSmk, before[0].Key.WrappedSmk) || !bytes.Equal(revoked.Key.Nonce, before[0].Key.Nonce) || !bytes.Equal(revoked.Key.KdfSalt, before[0].Key.KdfSalt) {
		t.Fatal("the revoke changed the wrap of the root key")
	}
	if revoked.Meta.Acceptance.BlockSeq != after[1].Meta.Acceptance.BlockSeq {
		t.Fatalf("the revoke is in block %d and the create in block %d, want one block", revoked.Meta.Acceptance.BlockSeq, after[1].Meta.Acceptance.BlockSeq)
	}
	if a := revoked.Meta.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER || a.Author != 7 || a.Version != 2 {
		t.Fatalf("the revoke is authored by %+v, want version 2 by user 7", a)
	}
	if _, err := mgr.VerifyRootKey(old); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("a verify of the revoked root key = %v, want ErrInvalidRootKey", err)
	}
	if id, err := mgr.VerifyRootKey(next); err != nil || id != after[1].Key.ID {
		t.Fatalf("a verify of the new root key = RootKey %d, %v, want %d", id, err, after[1].Key.ID)
	}
	fresh := mustOpen(t, t.TempDir(), store)
	if err := fresh.Unlock(old, store.Self()); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("an unlock with the revoked root key = %v, want ErrInvalidRootKey", err)
	}
	if err := fresh.UnlockAsRootKey(old); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("an unlock as the revoked root key = %v, want ErrInvalidRootKey", err)
	}
	if unlocked, _ := fresh.Status(); unlocked {
		t.Fatal("the revoked root key unlocked the store")
	}
	if err := fresh.UnlockAsRootKey(next); err != nil {
		t.Fatalf("an unlock with the new root key: %v", err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

func TestAnUnlockAsTheRootKeyIsAuthoredByIt(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	if _, err := mgr.RotateRootKey(store.Self()); err != nil {
		t.Fatal(err)
	}
	code, err := mgr.RotateRootKey(apigen.UserAuthor(7))
	if err != nil {
		t.Fatal(err)
	}
	id, err := mgr.VerifyRootKey(code)
	if err != nil || id != 2 {
		t.Fatalf("the root key verifies as RootKey %d, %v, want 2", id, err)
	}
	fresh := mustOpen(t, t.TempDir(), store)
	if err := fresh.UnlockAsRootKey(code); err != nil {
		t.Fatal(err)
	}
	slot, ok := findSlot(listKeyslots(store.Queries()), store.Self().ID)
	if !ok {
		t.Fatal("no machine keyslot after the unlock")
	}
	md, err := store.Queries().MetadataOf(t.Context(), apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, slot.ID)
	if err != nil {
		t.Fatal(err)
	}
	if a := md.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_ROOT_KEY || a.Author != id {
		t.Fatalf("the machine keyslot is authored by %+v, want root key %d", a, id)
	}
}

func formerRootKey(t *testing.T, store *state.Engine, mgr *Manager) (string, apigen.SecretKeyslot) {
	t.Helper()
	code, err := generateRootKey()
	if err != nil {
		t.Fatal(err)
	}
	salt := []byte("0123456789abcdef")
	wrapped, nonce, err := aeadSeal(rootKeyKEK(code, salt), mgr.smk, []byte("opendeploy-keyslot:recovery"))
	if err != nil {
		t.Fatal(err)
	}
	slot := apigen.SecretKeyslot{SmkVersion: mgr.version, WrappedSmk: wrapped, Nonce: nonce,
		Wrapping: apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{FormerRootKey: &apigen.FormerRootKey{KdfSalt: salt}}}}
	if err := state.Write(store, apigen.UserAuthor(7), func(q *pq.Queries, b *state.Block) error {
		if slot.ID, err = q.NextEntityID(t.Context(), apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT); err != nil {
			return err
		}
		b.Apply(t.Context(), pq.SecretKeyslotMutation(pq.Create, slot))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return code, slot
}

func TestAnOpenMovesTheFormerRootKeyIntoARootKey(t *testing.T) {
	dir := t.TempDir()
	store := openTestStore(t)
	mgr := mustOpen(t, dir, store)
	meta, err := mgr.Create("k", []byte("v"), store.Self(), 0, 0)
	if err != nil {
		t.Fatal(err)
	}
	code, slot := formerRootKey(t, store, mgr)
	if len(rootKeys(t, store)) != 0 {
		t.Fatal("the cluster holds a RootKey before the open")
	}
	written := lastBlock(t, store)

	opened := mustOpen(t, dir, store)
	keys := rootKeys(t, store)
	if len(keys) != 1 {
		t.Fatalf("after the open the root keys are %+v, want one", keys)
	}
	key := keys[0]
	if key.Key.RevokedAt.Present || key.Key.SmkVersion != slot.SmkVersion || !bytes.Equal(key.Key.WrappedSmk, slot.WrappedSmk) ||
		!bytes.Equal(key.Key.Nonce, slot.Nonce) || !bytes.Equal(key.Key.KdfSalt, slot.Wrapping.Value.FormerRootKey.KdfSalt) {
		t.Fatalf("the RootKey %+v does not hold the wrap of the keyslot %+v", key.Key, slot)
	}
	if a := key.Meta.Authorship; a.AuthorKind != store.Self().Kind || a.Author != store.Self().ID || a.Version != 1 {
		t.Fatalf("the RootKey is authored by %+v, want version 1 by the node of the primary", a)
	}
	slots, err := store.Queries().ListSecretKeyslots(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	for _, k := range slots {
		if k.Wrapping.Value.FormerRootKey != nil {
			t.Fatalf("the keyslot %d still holds the root key", k.ID)
		}
	}
	if len(slots) != 1 || slots[0].Wrapping.Value.MachineKey == nil {
		t.Fatalf("after the open the keyslots are %+v, want the machine keyslot alone", slots)
	}
	if got := lastBlock(t, store); got != written+1 {
		t.Fatalf("the open wrote blocks %d..%d, want one block", written+1, got)
	}
	if unlocked, configured := opened.Status(); !unlocked || !configured || !opened.RootKeyRotationDue() {
		t.Fatalf("after the open: unlocked %v, root key configured %v, rotation due %v; want all three", unlocked, configured, opened.RootKeyRotationDue())
	}
	if id, err := opened.VerifyRootKey(code); err != nil || id != key.Key.ID {
		t.Fatalf("the root key verifies as RootKey %d, %v, want %d", id, err, key.Key.ID)
	}

	fresh := mustOpen(t, t.TempDir(), store)
	if got := lastBlock(t, store); got != written+1 {
		t.Fatalf("a second open wrote block %d", got)
	}
	if unlocked, _ := fresh.Status(); unlocked {
		t.Fatal("a machine with no machine key is unlocked")
	}
	if err := fresh.UnlockAsRootKey(code); err != nil {
		t.Fatalf("an unlock with the root key: %v", err)
	}
	if got, ok := resolveForTest(fresh, meta.Ref()); !ok || got != "v" {
		t.Fatalf("a secret after the unlock = %q, %v", got, ok)
	}
	if err := store.Queries().VerifyLog(t.Context()); err != nil {
		t.Fatalf("the log does not verify: %v", err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())

	if _, err := opened.RotateRootKey(apigen.UserAuthor(7)); err != nil {
		t.Fatal(err)
	}
	if _, err := opened.VerifyRootKey(code); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("a verify of the moved root key after a rotation = %v, want ErrInvalidRootKey", err)
	}
	if opened.RootKeyRotationDue() {
		t.Fatal("a rotation is due after a user rotated the moved root key")
	}
}

func lastBlock(t *testing.T, store *state.Engine) int64 {
	t.Helper()
	seq, err := store.Queries().LastBlockSeq(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	return seq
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
	machine, ok := findSlot(slots, primary.ID)
	if !ok || len(slots) != 1 {
		t.Fatalf("after Initialize slots = %+v; want one machine slot for node %d", slots, primary.ID)
	}
	if machine.NodeID != primary.ID {
		t.Fatalf("machine slot = %+v", machine)
	}
	if _, err := mgr.RotateRootKey(apigen.UserAuthor(7)); err != nil {
		t.Fatalf("RotateRootKey: %v", err)
	}
	if _, err := mgr.RotateRootKey(apigen.UserAuthor(7)); err != nil {
		t.Fatalf("RotateRootKey again: %v", err)
	}
	if got := listKeyslots(store.Queries()); len(got) != 1 {
		t.Fatalf("after two rotations the keyslots are %+v; want the machine slot alone", got)
	}
	raw := sqlitedb.MustOpen(filepath.Join(dir, "primary.db"))
	defer raw.Close()
	var writes string
	if err := raw.QueryRow(`SELECT group_concat(entity_id || ':' || kind, ',') FROM (SELECT m.entity_id, m.kind FROM core_write_event_mutations m JOIN core_write_events e ON e.write_seq = m.write_seq
WHERE m.entity_type = ? AND e.author_kind = 1 AND e.author = 7 ORDER BY m.write_seq, m.idx)`,
		int64(apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY)).Scan(&writes); err != nil || writes != "1:1,2:1,1:2" {
		t.Fatalf("root key writes authored by user 7 = %q, %v; want 1:1,2:1,1:2 (a create, then a create with the revoke of the first)", writes, err)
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
	if _, ok := findSlot(listKeyslots(store.Queries()), primary.ID); ok {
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

// rename states the key of a secret as author.
func rename(store *state.Engine, id uint64, key string, author apigen.Author) error {
	return statetest.PlaceSecret(store, author, id, func(fs *apigen.SecretFs) { fs.Key = key })
}
