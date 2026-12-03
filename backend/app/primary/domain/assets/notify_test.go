package assets

import (
	"context"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func TestCreateAssetNotifiesSubscribers(t *testing.T) {
	settings := systemconfig.DefaultSettings(systemconfig.DefaultInitial())
	s := &Store{DB: openTestStore(t), Config: func() *apigen.ClusterSettings { return settings }, Loader: testLoader{}}
	store := s.DB

	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()

	if _, err := s.CreateAsset(context.Background(), "notify-check.txt", 1, 0, apigen.UserAuthor(1), []byte("hello")); err != nil {
		t.Fatalf("CreateAsset: %v", err)
	}

	select {
	case block := <-sub:
		mutations := slices.Collect(block.Mutations())
		if len(mutations) != 1 || mutations[0].Type() != apigen.CoreEntityType_CORE_ENTITY_ASSET || mutations[0].Kind() != apigen.MutationKind_MUTATION_KIND_CREATE {
			t.Fatalf("asset transaction = %+v", block)
		}
		asset := mutations[0].Entity().Value.Asset
		if asset == nil || asset.Fs.Key != "notify-check.txt" {
			t.Fatalf("asset.Fs = %+v", asset.Fs)
		}
		stored, ok := GetAsset(store.Queries(), mutations[0].EntityID())
		if mutations[0].EntityID() == 0 || !ok || stored.ValueVersion != 1 {
			t.Fatalf("asset = %+v, want a first content version with an id", asset)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("no asset update was published within 2s of CreateAsset")
	}
}
