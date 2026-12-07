package nodes

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestNodeObservedClockMonotonic(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := ensureNode(store, "primary", "primary", testUnderlay, "")
	before := lastBlock(t, store)
	Connected(store, node.ID, "", node.CreatedAt)
	first := erru.Must(store.Queries().ListLatestNodeObservedStatuses(context.Background()))[0]
	Disconnected(store, node.ID)
	second := erru.Must(store.Queries().ListLatestNodeObservedStatuses(context.Background()))[0]
	if !second.UpdatedAt.Value.After(first.UpdatedAt.Value) || !first.UpdatedAt.Present {
		t.Fatalf("node clocks: %v, %v", first.UpdatedAt, second.UpdatedAt)
	}
	if lastBlock(t, store) != before+2 {
		t.Fatal("observed writes did not each cut one block")
	}
}

// nodeVersion counts the node's writes in the log.
func nodeVersion(t testing.TB, store *state.Engine, id uint64) int {
	t.Helper()
	ctx := context.Background()
	count := 0
	for _, b := range erru.Must(store.Queries().Blocks(ctx, 0, lastBlock(t, store))) {
		for m := range b.Mutations() {
			if m.Type() == apigen.CoreEntityType_CORE_ENTITY_NODE && m.EntityID() == id {
				count++
			}
		}
	}
	return count
}
