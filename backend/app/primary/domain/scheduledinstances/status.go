package scheduledinstances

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

func (s Store) MustWriteScheduledInstanceStatus(instanceID uint64, f func(*apigen.ScheduledInstanceStatus) bool) {
	WriteStatus(s.Service, instanceID, f)
}

func (s Store) FetchScheduledInstance(instanceID uint64) *apigen.ScheduledInstance {
	inst, err := Live(context.Background(), s.Queries(), instanceID)
	if err != nil {
		return nil
	}
	return inst
}

func Live(ctx context.Context, q *pq.Queries, instanceID uint64) (*apigen.ScheduledInstance, error) {
	event, err := q.GetScheduledInstance(ctx, instanceID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if event.Value.State == apigen.ScheduledInstanceTarget_SCHEDULED_INSTANCE_TARGET_FINALIZED {
		return nil, nil
	}
	inst := event.Value
	return &inst, nil
}

func WriteStatus(store *state.Service, instanceID uint64, f func(*apigen.ScheduledInstanceStatus) bool) {
	ctx := context.Background()
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		inst, err := Live(ctx, q, instanceID)
		if err != nil || inst == nil {
			return err
		}
		current, err := q.GetLatestScheduledInstanceStatus(ctx, instanceID)
		if errors.Is(err, sql.ErrNoRows) {
			current = &apigen.ScheduledInstanceStatus{}
		} else if err != nil {
			return err
		}
		current.ScheduledInstanceID = instanceID
		if !f(current) {
			return nil
		}
		current.ScheduledInstanceID = instanceID
		return writeStatus(ctx, q, u, current)
	}); err != nil {
		panic(fmt.Sprintf("write scheduled instance status: %v", err))
	}
}

func WriteReplicatedStatus(store *state.Service, st *apigen.ScheduledInstanceStatus) {
	if st == nil || st.ScheduledInstanceID == 0 || !st.UpdatedAt.Present {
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

func writeStatus(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, st *apigen.ScheduledInstanceStatus) error {
	event, err := q.GetScheduledInstance(ctx, st.ScheduledInstanceID)
	if err != nil {
		return err
	}
	previous, err := q.GetLatestScheduledInstanceStatus(ctx, event.Value.ID)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	if previous != nil && st.UpdatedAt.Value.Before(previous.UpdatedAt.Value) {
		return nil
	}
	return q.Apply(ctx, u, pq.ScheduledInstanceStatusMutation(u.Seq, time.Now().UnixMilli(), pq.CanonicalScheduledInstanceStatus(st)))
}
