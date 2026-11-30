package instances

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type Store struct {
	*state.Service
}

func (s Store) MustWriteInstanceStatus(instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	WriteStatus(s.Service, instanceID, f)
}

func (s Store) FetchInstance(instanceID uint64) *apigen.Instance {
	inst, err := Live(context.Background(), s.Queries(), instanceID)
	if err != nil {
		return nil
	}
	return inst
}

func Live(ctx context.Context, q *pq.Queries, instanceID uint64) (*apigen.Instance, error) {
	event, err := q.GetInstance(ctx, instanceID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if event.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		return nil, nil
	}
	inst := event.Value
	return &inst, nil
}

func WriteStatus(store *state.Service, instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	ctx := context.Background()
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		inst, err := Live(ctx, q, instanceID)
		if err != nil || inst == nil {
			return err
		}
		current, err := q.GetLatestInstanceStatus(ctx, instanceID)
		if errors.Is(err, sql.ErrNoRows) {
			current = &apigen.InstanceStatus{}
		} else if err != nil {
			return err
		}
		current.InstanceID = instanceID
		if !f(current) {
			return nil
		}
		current.InstanceID = instanceID
		return writeStatus(ctx, q, u, current)
	}); err != nil {
		panic(fmt.Sprintf("write instance status: %v", err))
	}
}

func WriteReplicatedStatus(store *state.Service, st *apigen.InstanceStatus) {
	if st == nil || st.InstanceID == 0 || !st.UpdatedAt.Present {
		return
	}
	ctx := context.Background()
	current := *st
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		return writeStatus(ctx, q, u, &current)
	}); err != nil && !errors.Is(err, sql.ErrNoRows) {
		panic(fmt.Sprintf("write replicated instance status: %v", err))
	}
}

func writeStatus(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, st *apigen.InstanceStatus) error {
	event, err := q.GetInstance(ctx, st.InstanceID)
	if err != nil {
		return err
	}
	previous, err := q.GetLatestInstanceStatus(ctx, event.Value.ID)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	if previous != nil && st.UpdatedAt.Value.Before(previous.UpdatedAt.Value) {
		return nil
	}
	return q.Apply(ctx, u, pq.InstanceStatusMutation(u.Seq, time.Now().UnixMilli(), pq.CanonicalInstanceStatus(st)))
}
