package reconciler

import (
	"context"
	"fmt"
	"log/slog"
	"slices"
	"sync"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/storage"
)

// instances is the reconciler's copy of the instances of its desired state,
// each with its latest status. It is the store the operator, the runners
// and the netproxy writer read and subscribe to. It holds live instances
// only: a finalized instance is published as FINALIZED and removed.
type instances struct {
	mu          sync.Mutex
	scheduled   map[uint64]*apigen.InstanceState
	subscribers []*subscriber
	closed      bool
	// report hands each status written to the core, with the config of its
	// instance. It is called under mu, so the statuses of an instance reach
	// the core in the order written.
	report func(apigen.InstanceStatus, *apigen.DeploymentRecord)
}

func newInstances(report func(apigen.InstanceStatus, *apigen.DeploymentRecord)) *instances {
	return &instances{scheduled: make(map[uint64]*apigen.InstanceState), report: report}
}

const subscriberBuffer = 1_000

type subscriber struct {
	predicate storage.InstancePredicate
	ch        chan []apigen.InstanceState
}

// apply takes the instances of a desired state. A FINALIZED instance is
// published and removed. When snapshot is set, every instance held and
// absent from items is finalized too, and its id returned: the primary's
// snapshot is its complete set of assignments for the node, and no FINALIZED
// update can arrive for an instance it no longer knows.
//
// The status an item carries is the core's. It is taken for an instance
// that holds no status here: the reconciler's own is newer.
func (s *instances) apply(items []apigen.InstanceState, snapshot bool) []uint64 {
	s.mu.Lock()
	defer s.mu.Unlock()
	var stale []uint64
	if snapshot {
		present := make(map[uint64]struct{}, len(items))
		for i := range items {
			present[items[i].Instance.ID] = struct{}{}
		}
		for id := range s.scheduled {
			if _, ok := present[id]; !ok {
				stale = append(stale, id)
			}
		}
		slices.Sort(stale)
	}
	for i := range items {
		item := items[i]
		if item.Instance.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			s.finalizeLocked(&item)
			continue
		}
		if existing := s.scheduled[item.Instance.ID]; existing != nil && existing.Status.Present {
			item.Status = existing.Status
		}
		s.scheduled[item.Instance.ID] = &item
		s.notifyLocked(item.Instance.ID)
	}
	for _, id := range stale {
		s.finalizeLocked(s.scheduled[id])
	}
	return stale
}

// finalizeAll finalizes every instance held and returns how many.
func (s *instances) finalizeAll() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	held := make([]*apigen.InstanceState, 0, len(s.scheduled))
	for _, state := range s.scheduled {
		held = append(held, state)
	}
	for _, state := range held {
		s.finalizeLocked(state)
	}
	return len(held)
}

// finalizeLocked publishes a FINALIZED state, so the operator tears the
// workload down rather than merely forgetting about it, and removes the
// instance.
func (s *instances) finalizeLocked(state *apigen.InstanceState) {
	id := state.Instance.ID
	cp := *state
	cp.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
	if existing := s.scheduled[id]; existing != nil && existing.Status.Present {
		cp.Status = existing.Status
	}
	s.scheduled[id] = &cp
	s.notifyLocked(id)
	delete(s.scheduled, id)
}

func (s *instances) FetchScheduledSnapshot() []apigen.InstanceState {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.snapshotLocked()
}

// MustFetchScheduledSnapshotAndSubscribe returns the instances held and a
// channel of each change after them, of the instances the predicate takes
// (every one for a nil predicate).
func (s *instances) MustFetchScheduledSnapshotAndSubscribe(predicate storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func()) {
	s.mu.Lock()
	defer s.mu.Unlock()
	snapshot := slices.DeleteFunc(s.snapshotLocked(), func(state apigen.InstanceState) bool { return predicate != nil && !predicate(state) })
	sub := &subscriber{predicate: predicate, ch: make(chan []apigen.InstanceState, subscriberBuffer)}
	if !s.closed {
		s.subscribers = append(s.subscribers, sub)
	}
	return snapshot, sub.ch, func() {
		s.mu.Lock()
		defer s.mu.Unlock()
		for i, current := range s.subscribers {
			if current == sub {
				s.subscribers = append(s.subscribers[:i], s.subscribers[i+1:]...)
				close(sub.ch)
				return
			}
		}
	}
}

func (s *instances) MustWriteInstanceStatus(instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	ctx := logu.AddTag(context.Background(), "Instances")
	ctx = logu.AddKV(ctx, "instance_id", instanceID)

	state := s.scheduled[instanceID]
	if state == nil {
		slog.WarnContext(ctx, "status write for unknown instance")
		return
	}
	current := state.Status.Value
	current.InstanceID = instanceID
	if !f(&current) {
		return
	}
	current.InstanceID = instanceID
	s.report(current, &state.Config)
	state.Status = apigen.Some(current)
	slog.InfoContext(ctx, fmt.Sprintf("instance status published updatedAt=%v preparerStatus=%v runnerStatus=%v",
		current.UpdatedAt.Value, current.Preparer.Value.Rollup(), current.Runner.Value.Status))
	s.notifyLocked(instanceID)
}

// FetchInstance returns the assignment alone. Callers reconciling a
// decision made earlier use it to confirm the placement still exists and is
// still in the state they left it in.
func (s *instances) FetchInstance(instanceID uint64) *apigen.Instance {
	s.mu.Lock()
	defer s.mu.Unlock()
	state := s.scheduled[instanceID]
	if state == nil {
		return nil
	}
	cp := state.Instance
	return &cp
}

func (s *instances) snapshotLocked() []apigen.InstanceState {
	out := make([]apigen.InstanceState, 0, len(s.scheduled))
	for _, state := range s.scheduled {
		if state.Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			out = append(out, *state)
		}
	}
	return out
}

func (s *instances) notifyLocked(id uint64) {
	held := s.scheduled[id]
	if held == nil {
		return
	}
	state := *held
	name := ""
	if state.Config.Deployment.Name != "" {
		name = fmt.Sprintf("%d:%d:%s", state.Config.Deployment.SpaceID, state.Instance.NodeID, state.Config.Deployment.Name)
	}
	ctx := logu.AddTag(context.Background(), "Instances")
	slog.InfoContext(ctx, fmt.Sprintf("notify instance name=%s version=%d targetState=%v hasPreparer=%t hasRunner=%t",
		name, state.Config.Version(), state.Instance.State,
		state.Status.Value.Preparer.Present, state.Status.Value.Runner.Present),
		"instance_id", id,
		"dep", state.Instance.Deployment.DeploymentID,
	)
	kept := s.subscribers[:0]
	for _, sub := range s.subscribers {
		if sub.predicate != nil && !sub.predicate(state) {
			kept = append(kept, sub)
			continue
		}
		select {
		case sub.ch <- []apigen.InstanceState{state}:
			kept = append(kept, sub)
		default:
			slog.ErrorContext(ctx, "instance subscriber overflowed; closing its channel")
			close(sub.ch)
		}
	}
	for i := len(kept); i < len(s.subscribers); i++ {
		s.subscribers[i] = nil
	}
	s.subscribers = kept
}
