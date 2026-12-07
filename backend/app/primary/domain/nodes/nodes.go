package nodes

import (
	"context"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	NodeRolePrimary   = apigen.NodeRole_NODE_ROLE_PRIMARY
	NodeRoleSecondary = apigen.NodeRole_NODE_ROLE_SECONDARY
)

func ListNodes(q *pq.Queries) []*state.Node {
	rows := erru.Must(q.ListNodeRows(context.Background(), pq.MemberNodeStatuses))
	out := make([]*state.Node, 0, len(rows))
	for _, row := range rows {
		out = append(out, state.NodeOf(row))
	}
	return out
}

// observe writes the next status the primary observed of a node: the latest
// as change makes it.
func observe(store *state.Engine, nodeID uint64, change func(st *apigen.NodeObservedStatus), then func(ctx context.Context, q *pq.Queries, b *state.Block)) {
	ctx := context.Background()
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		status, err := q.LatestNodeObservedStatus(ctx, nodeID)
		if err != nil {
			return err
		}
		change(status)
		status.BumpUpdatedAt()
		write, err := q.NextNodeObservedStatus(ctx, status)
		if err != nil {
			return err
		}
		b.Apply(ctx, write)
		if then != nil {
			then(ctx, q, b)
		}
		return nil
	}); err != nil {
		panic(fmt.Sprintf("observed status of node %d: %v", nodeID, err))
	}
}

// Connected states that a node opened a session with the primary from an
// address.
func Connected(store *state.Engine, nodeID uint64, remoteAddress string, at time.Time) {
	observe(store, nodeID, func(st *apigen.NodeObservedStatus) {
		st.IsConnected = true
		st.LastConnectedAt = apigen.TimeOf(time.UnixMilli(at.UnixMilli()))
		st.RemoteAddress = remoteAddress
	}, nil)
}

// Disconnected states that the session of a node ended, and settles what
// waited for the node.
func Disconnected(store *state.Engine, nodeID uint64) {
	observe(store, nodeID, func(st *apigen.NodeObservedStatus) { st.IsConnected = false },
		func(ctx context.Context, q *pq.Queries, b *state.Block) { state.NodeDisconnected(ctx, q, b, nodeID) })
}

// Requested states the address a machine asked for enrolment from.
func Requested(store *state.Engine, nodeID uint64, remoteAddress string) {
	observe(store, nodeID, func(st *apigen.NodeObservedStatus) { st.RemoteAddress = remoteAddress }, nil)
}
