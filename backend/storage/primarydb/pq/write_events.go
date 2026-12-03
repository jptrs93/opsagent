package pq

import (
	"context"
	"database/sql"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
)

// seedWriteLogGenesis writes block 1 of a fresh database: the two spaces and
// the built-in node access policies every cluster starts with, written like
// every later block, at the time the log was born. Its author is node 0: the
// primary has no node yet.
func seedWriteLogGenesis(db *sql.DB) {
	ctx := context.Background()
	q := &Queries{db: &conn{raw: db, root: db, failure: &failure{}}}
	last, seal, err := q.LastSeal(ctx)
	if err != nil {
		panic(fmt.Errorf("write log genesis: %w", err))
	}
	if last > 0 {
		return
	}
	var genesis []Mutation
	for _, sp := range []apigen.Space{{ID: 0, Name: "_system"}, {ID: 1, Name: "global"}} {
		genesis = append(genesis, SpaceMutation(Create, sp))
	}
	for i, policy := range nodeaccess.Builtins() {
		genesis = append(genesis, NodeAccessPolicyMutation(Create, uint64(i+1), policy))
	}
	err = q.Tx(ctx, func(tx *Queries) error {
		w := tx.OpenBlock(last, seal)
		w.Begin(apigen.NodeAuthor(0).Header(time.Now().UnixMilli()))
		if _, err := w.apply(ctx, genesis); err != nil {
			return err
		}
		if err := w.end(ctx); err != nil {
			return err
		}
		_, err := w.Seal(ctx)
		return err
	})
	if err != nil {
		panic(fmt.Errorf("write log genesis: %w", err))
	}
}
