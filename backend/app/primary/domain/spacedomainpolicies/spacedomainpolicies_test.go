package spacedomainpolicies

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// The genesis of a cluster holds the default policy, and nothing writes it
// again: a delete by an operator stays over a restart.
func TestAClusterStartsWithTheDefaultPolicyAndADeleteOfItStays(t *testing.T) {
	ctx := context.Background()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	held := erru.Must(Values(ctx, store.Queries()))
	if len(held) != 1 || held[0].Name != domainpolicy.DefaultName {
		t.Fatalf("the policies of a new cluster = %+v, want the default alone", held)
	}
	if err := state.Write(store, apigen.UserAuthor(1), func(_ *pq.Queries, b *state.Block) error {
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, held[0].ID))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}
	store = statetest.Open(dbPath)
	defer store.Close()
	if got := erru.Must(Values(ctx, store.Queries())); len(got) != 0 {
		t.Fatalf("the default is held again after an operator deleted it: %+v", got)
	}
}
