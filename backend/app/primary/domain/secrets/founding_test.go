package secrets

import (
	"bytes"
	"errors"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/founding"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func foundingMaster(t *testing.T, m *Manager, p founding.Prepared) founding.Master {
	t.Helper()
	raw, err := aeadOpen(m.smk, p.SealedMaster.Ciphertext, p.SealedMaster.Nonce, []byte(foundingMasterAAD))
	if err != nil {
		t.Fatalf("opening the sealed master: %v", err)
	}
	return founding.MasterFromBytes(raw)
}

func heldFounding(t *testing.T, store *state.Engine) founding.Prepared {
	t.Helper()
	p, held := Founding(store.Queries())
	if !held {
		t.Fatal("the cluster holds no founding material")
	}
	return p
}

func assertFoundingOf(t *testing.T, mgr *Manager, store *state.Engine, code string) founding.Prepared {
	t.Helper()
	p := heldFounding(t, store)
	if p.LeaderNodeID != store.Self().ID || p.Root.ID != founding.RootID {
		t.Fatalf("the founding names leader %d and root %d", p.LeaderNodeID, p.Root.ID)
	}
	secret := founding.RootSecret(code, p.Root.KdfSalt)
	if !bytes.Equal(founding.DeriveRoot(secret, p.Root.KdfSalt).Encode(), p.Root.Encode()) {
		t.Fatal("the root record is not the one of the root key")
	}
	if !bytes.Equal(p.RootSigningPublicKey, founding.FounderPublicKey(code)) {
		t.Fatal("the control root is not the one of the root key")
	}
	master := foundingMaster(t, mgr, p)
	key, keeper, identity, err := founding.OpenRecoverySlots(p.TenantID, secret, p.RecoverySlots)
	if err != nil {
		t.Fatalf("the root key does not open the recovery slots: %v", err)
	}
	if !bytes.Equal(key, master.Key) || !bytes.Equal(keeper, master.Keeper) || !bytes.Equal(identity, master.Identity) {
		t.Fatal("the recovery slots hold another master than the sealed one")
	}
	if !bytes.Equal(p.LeaderSigningPublicKey, master.SigningPublicKey()) || !bytes.Equal(p.TenantID, p.Statement().TenantID()) {
		t.Fatal("the statement is not the one of the sealed master")
	}
	return p
}

func TestARotationPreparesTheFoundingWithTheKeyItMakes(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	if _, held := Founding(store.Queries()); held {
		t.Fatal("a cluster with no root key holds founding material")
	}
	first, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatal(err)
	}
	before := assertFoundingOf(t, mgr, store, first)
	second, err := mgr.RotateRootKey(apigen.UserAuthor(7))
	if err != nil {
		t.Fatal(err)
	}
	after := assertFoundingOf(t, mgr, store, second)
	if bytes.Equal(before.TenantID, after.TenantID) {
		t.Fatal("the rotation kept the founding of the key before it")
	}
	if _, _, _, err := founding.OpenRecoverySlots(after.TenantID, founding.RootSecret(first, after.Root.KdfSalt), after.RecoverySlots); err == nil {
		t.Fatal("the replaced root key opens the recovery slots")
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

func TestThePreparationIsMadeWithTheCurrentRootKey(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	if err := mgr.PrepareMigration("anything"); !errors.Is(err, ErrNoRootKey) {
		t.Fatalf("with no root key err = %v, want ErrNoRootKey", err)
	}
	code, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatal(err)
	}
	made := heldFounding(t, store)
	if err := mgr.PrepareMigration(code + "A"); !errors.Is(err, ErrInvalidRootKey) {
		t.Fatalf("a wrong root key err = %v, want ErrInvalidRootKey", err)
	}
	if kept := heldFounding(t, store); !bytes.Equal(kept.TenantID, made.TenantID) {
		t.Fatal("a refused preparation replaced the founding")
	}
	if err := mgr.PrepareMigration(strings.ToLower(strings.ReplaceAll(code, "-", " "))); err != nil {
		t.Fatal(err)
	}
	again := assertFoundingOf(t, mgr, store, code)
	if bytes.Equal(again.TenantID, made.TenantID) {
		t.Fatal("the preparation kept the founding before it")
	}
	locked, err := Open(t.TempDir(), store)
	if err != nil {
		t.Fatal(err)
	}
	if err := locked.PrepareMigration(code); !errors.Is(err, ErrLocked) {
		t.Fatalf("a locked store err = %v, want ErrLocked", err)
	}
}

func TestFoundingOfAReplacedRootKeyIsNotHeld(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	if _, err := mgr.RotateRootKey(store.Self()); err != nil {
		t.Fatal(err)
	}
	row, err := store.Queries().GetMigrationFounding(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	if _, err := mgr.RotateRootKey(store.Self()); err != nil {
		t.Fatal(err)
	}
	if err := store.Queries().SetMigrationFounding(t.Context(), row.RootKeyID, row.Data); err != nil {
		t.Fatal(err)
	}
	if _, held := Founding(store.Queries()); held {
		t.Fatal("the founding of a revoked root key counts as held")
	}
}

func TestTheSealedMasterOpensAfterTheMachineKeyIsLost(t *testing.T) {
	store := openTestStore(t)
	mgr := mustOpen(t, t.TempDir(), store)
	code, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatal(err)
	}
	p := heldFounding(t, store)
	want := foundingMaster(t, mgr, p)
	fresh := mustOpen(t, t.TempDir(), store)
	if err := fresh.UnlockAsRootKey(code); err != nil {
		t.Fatal(err)
	}
	if got := foundingMaster(t, fresh, heldFounding(t, store)); !bytes.Equal(got.Bytes(), want.Bytes()) {
		t.Fatal("the store unlocked with the root key opens another master")
	}
}
