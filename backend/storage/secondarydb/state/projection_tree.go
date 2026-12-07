package state

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/sq"
)

// WriteProjectionTree stores what a frame changed of the projection tree, in
// one transaction.
func (s *Service) WriteProjectionTree(tree *projection.Stored) {
	s.mu.Lock()
	defer s.mu.Unlock()
	ctx := context.Background()
	if err := s.q.Tx(ctx, func(q *sq.Queries) error { return writeProjectionTree(ctx, q, tree) }); err != nil {
		panic(fmt.Sprintf("writing the projection tree: %v", err))
	}
}

func writeProjectionTree(ctx context.Context, q *sq.Queries, tree *projection.Stored) error {
	if tree.Full {
		if err := q.ClearProjectionTree(ctx); err != nil {
			return err
		}
	}
	for _, p := range tree.DeleteUnder {
		if err := q.DeleteProjectionTreeUnder(ctx, []byte(p.Key())); err != nil {
			return err
		}
	}
	for _, p := range tree.DeleteAt {
		if err := q.DeleteProjectionTreeAt(ctx, []byte(p.Key())); err != nil {
			return err
		}
	}
	for _, n := range tree.Put {
		row := sq.ProjectionTreeRow{Path: []byte(n.Path.Key()), Leaf: n.Leaf, Kind: sq.ProjectionTreeLeaf}
		if n.Branch {
			row.Kind, row.Leaf = sq.ProjectionTreeBranch, nil
		}
		if err := q.PutProjectionTreeRow(ctx, row); err != nil {
			return err
		}
	}
	return upsertLocalKV(ctx, q, storage.LocalKVProjectionTreeSpine, tree.Spine)
}

// StoredProjectionTree reads the pruned tree the node last stored and checks
// it against the root it was stored with. ok is false when none is stored.
func (s *Service) StoredProjectionTree(nodeID uint64) (received *projection.Received, ok bool, err error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	ctx := context.Background()
	var spine []byte
	var rows []sq.ProjectionTreeRow
	if err := s.q.Tx(ctx, func(q *sq.Queries) error {
		var err error
		if spine, err = q.GetLocalKV(ctx, storage.LocalKVProjectionTreeSpine); err != nil {
			return err
		}
		rows, err = q.ListProjectionTree(ctx)
		return err
	}); err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return nil, false, nil
		}
		return nil, false, err
	}
	nodes := make([]projection.StoredNode, len(rows))
	for i, row := range rows {
		nodes[i] = projection.StoredNode{Path: projection.PathOf(string(row.Path)), Leaf: row.Leaf, Branch: row.Kind == sq.ProjectionTreeBranch}
	}
	received, err = projection.Restore(nodeID, spine, nodes)
	if err != nil {
		return nil, true, fmt.Errorf("the stored projection tree does not read back: %w", err)
	}
	return received, true, nil
}
