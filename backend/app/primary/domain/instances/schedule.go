package instances

import (
	"context"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const sweepInterval = 2 * time.Second

// ScheduleAll has the scheduler's rules look at every active deployment and
// every deployment that still has an instance. The primary runs it once at
// its start.
func ScheduleAll(ctx context.Context, store *state.Engine) error {
	return state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		active, err := q.ListActiveDeployments(ctx)
		if err != nil {
			return err
		}
		live, err := q.ListNonFinalInstances(ctx)
		if err != nil {
			return err
		}
		for _, row := range active {
			b.Schedule(row.Deployment.ID)
		}
		for _, inst := range live {
			b.Schedule(inst.Value.Deployment.DeploymentID)
		}
		return nil
	})
}

// SweepDraining has the rules look at every deployment with a draining
// instance. A drain ends on a deadline or once its decision is in force, and
// neither is a write that names the deployment.
func SweepDraining(ctx context.Context, store *state.Engine) error {
	return state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		ids, err := q.ListDrainingDeploymentIDs(ctx)
		if err != nil {
			return err
		}
		b.Schedule(ids...)
		return nil
	})
}

// RunSweep queues SweepDraining after every block that put an instance into
// draining and on a timer, until ctx ends. A drain decided in a block is
// first judged in a later one, and a decision that changed no route is in
// force at once, so the sweep after the block is what ends it.
func RunSweep(ctx context.Context, store *state.Engine) {
	_, written, unsubscribe := state.Subscribe(store, func() struct{} { return struct{}{} }, func(c *state.Commit) (struct{}, bool) {
		for m := range c.Block.Mutations() {
			if e := m.Entity(); e != nil && e.Value.Instance != nil && e.Value.Instance.State == apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING {
				return struct{}{}, true
			}
		}
		return struct{}{}, false
	})
	defer unsubscribe()
	timer := time.NewTicker(sweepInterval)
	defer timer.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case _, open := <-written:
			if !open {
				written = nil
				continue
			}
		case <-timer.C:
		}
		_ = SweepDraining(ctx, store)
	}
}
