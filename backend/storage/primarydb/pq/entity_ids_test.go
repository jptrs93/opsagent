package pq

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestTheIdsOfDeploymentsAndInstancesStartAfterTheProxy(t *testing.T) {
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	for _, typ := range []apigen.CoreEntityType{apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, apigen.CoreEntityType_CORE_ENTITY_INSTANCE} {
		peek, err := q.PeekEntityID(context.Background(), typ)
		if err != nil {
			t.Fatal(err)
		}
		first, err := q.NextEntityID(context.Background(), typ)
		if err != nil {
			t.Fatal(err)
		}
		second, err := q.NextEntityID(context.Background(), typ)
		if err != nil {
			t.Fatal(err)
		}
		if peek != 2 || first != 2 || second != 3 {
			t.Fatalf("%v ids: peek %d, then %d and %d, want 2, 2 and 3", typ, peek, first, second)
		}
	}
	if id, err := q.NextEntityID(context.Background(), apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE); err != nil || id != 1 {
		t.Fatalf("the first id of a node profile = %d, %v, want 1", id, err)
	}
}
