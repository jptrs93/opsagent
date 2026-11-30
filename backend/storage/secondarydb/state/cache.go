package state

import (
	"context"
	"fmt"
	"log/slog"

	"github.com/jptrs93/goutil/logu"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
)

func (s *Service) FetchScheduledSnapshot(predicate storage.InstancePredicate) []apigen.InstanceState {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.snapshotLocked(predicate)
}

const subscriberBuffer = 1_000

type subscriber struct {
	predicate storage.InstancePredicate
	ch        chan []apigen.InstanceState
}

func (s *Service) MustFetchScheduledSnapshotAndSubscribe(predicate storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func()) {
	s.mu.Lock()
	defer s.mu.Unlock()
	snapshot := s.snapshotLocked(predicate)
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

func (s *Service) MustWriteInstanceStatus(instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	ctx := logu.AddTag(context.Background(), "Store")
	ctx = logu.AddKV(ctx, "scheduled_instance", instanceID)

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

	s.persistStatus(ctx, &current)

	state.Status = apigen.Some(current)
	slog.InfoContext(ctx, fmt.Sprintf("instance status published updatedAt=%v preparerStatus=%v runnerStatus=%v",
		current.UpdatedAt.Value, current.Preparer.Value.Rollup(), current.Runner.Value.Status))
	s.notifyInstanceLocked(instanceID)
}

// FetchInstance returns the assignment alone. Callers reconciling a
// decision made earlier use it to confirm the placement still exists and is
// still in the state they left it in.
func (s *Service) FetchInstance(instanceID uint64) *apigen.Instance {
	s.mu.Lock()
	defer s.mu.Unlock()
	state := s.scheduled[instanceID]
	if state == nil {
		return nil
	}
	cp := state.Instance
	return &cp
}

func (s *Service) snapshotLocked(predicate storage.InstancePredicate) []apigen.InstanceState {
	out := make([]apigen.InstanceState, 0, len(s.scheduled))
	for id, state := range s.scheduled {
		if state.Instance.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			continue
		}
		item := s.stateLocked(id)
		if predicate != nil && !predicate(item) {
			continue
		}
		out = append(out, item)
	}
	return out
}

func (s *Service) stateLocked(id uint64) apigen.InstanceState {
	state := s.scheduled[id]
	if state == nil {
		return apigen.InstanceState{}
	}
	return *state
}

func (s *Service) notifyInstanceLocked(id uint64) {
	state := s.stateLocked(id)
	if state.Instance.ID == 0 {
		return
	}
	name := ""
	if state.Config.Deployment.Name != "" {
		name = fmt.Sprintf("%d:%d:%s", state.Instance.SpaceID, state.Instance.NodeID, state.Config.Deployment.Name)
	}
	ctx := logu.AddTag(context.Background(), "Store")
	slog.InfoContext(ctx, fmt.Sprintf("store: notify instance name=%s configVersion=%d targetState=%v hasPreparer=%t hasRunner=%t",
		name, state.Config.Meta.SpecVersion, state.Instance.State,
		state.Status.Value.Preparer.Present, state.Status.Value.Runner.Present),
		"scheduled_instance", id,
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
