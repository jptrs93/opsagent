package secrets

import (
	"context"
	"errors"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func openTestStore(t *testing.T) *state.Engine {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	return store
}

func testSealFunc(value byte) SealFunc {
	return func(uint64) (SealedValue, error) {
		return SealedValue{SMKVersion: 1, Ciphertext: []byte{value}, Nonce: []byte{value}}, nil
	}
}

func TestSecretSoftDeleteHidesRowAndFreesName(t *testing.T) {
	store := openTestStore(t)
	sec, err := CreateWithVersion(store, "token", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(1))
	if err != nil {
		t.Fatalf("create secret: %v", err)
	}
	if err := state.Write(store, apigen.UserAuthor(1), func(_ *pq.Queries, b *state.Block) error {
		b.Apply(context.Background(), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SECRET, sec.SecretID))
		return nil
	}); err != nil {
		t.Fatalf("delete secret: %v", err)
	}
	if _, ok := IDByName(store.Queries(), nodes.DefaultSpaceID, "token"); ok {
		t.Fatal("deleted secret still resolves by name")
	}
	if got := ListVersionRecords(store.Queries()); len(got) != 0 {
		t.Fatalf("deleted secret leaked %d records into the manager load", len(got))
	}
	if _, err := CreateWithVersion(store, "token", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(2)); err != nil {
		t.Fatalf("recreate secret with freed name: %v", err)
	}
}

func TestACreateWhoseSealFailsTakesNoID(t *testing.T) {
	store := openTestStore(t)
	first, err := CreateWithVersion(store, "first", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(1))
	if err != nil {
		t.Fatal(err)
	}
	refused := errors.New("no key")
	if _, err := CreateWithVersion(store, "unsealed", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), func(uint64) (SealedValue, error) { return SealedValue{}, refused }); !errors.Is(err, refused) {
		t.Fatalf("a create whose seal fails = %v, want %v", err, refused)
	}
	second, err := CreateWithVersion(store, "second", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(2))
	if err != nil || second.SecretID != first.SecretID+1 {
		t.Fatalf("the create after a failed seal = secret %d, %v, want %d: a failed create takes no id", second.SecretID, err, first.SecretID+1)
	}
}
