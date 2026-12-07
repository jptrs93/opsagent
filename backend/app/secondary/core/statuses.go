package core

import (
	"context"
	"fmt"
	"log/slog"
	"slices"
	"sync"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type statusStore interface {
	AdoptStatusVersion(instanceID uint64, held uint32)
	StatusesAbove(instanceID uint64, version uint32) []apigen.StatusVersion
}

// statusSender is the one sender of statuses of a session. It states them
// as writes of the operation group of instance statuses, one write at a
// time: the next is stated once the primary has answered the last. held is,
// for each instance, the version the primary holds: it starts at the version
// a snapshot states, at 0 for an instance that arrives later, which has no
// status on the primary, and moves with each write the primary made. Nothing
// is sent before the first snapshot of the session. A write holds every
// status above the held version of every instance that has one, so the
// primary writes them as one block.
type statusSender struct {
	mu      sync.Mutex
	out     *outbox
	store   statusStore
	held    map[uint64]uint32
	pending map[uint64]struct{}
	// left is the instances the primary refused a status of: instances this
	// node does not run any more. No status of them is stated again in the
	// session.
	left   map[uint64]struct{}
	flight []apigen.StatusVersion
	seq    uint64
	synced bool
}

func newStatusSender(out *outbox, store statusStore) *statusSender {
	return &statusSender{out: out, store: store, held: map[uint64]uint32{}, pending: map[uint64]struct{}{}, left: map[uint64]struct{}{}}
}

// snapshot takes the version the primary holds for each instance of a
// snapshot and states every status above it.
func (s *statusSender) snapshot(items []apigen.NodeInstance) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	for i := range items {
		id, held := items[i].Instance.ID, items[i].StatusVersion
		s.store.AdoptStatusVersion(id, held)
		s.held[id] = held
		s.pending[id] = struct{}{}
	}
	s.synced = true
	return s.state()
}

// changed states the statuses of the given instances that the primary does
// not hold yet.
func (s *statusSender) changed(ids []uint64) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, id := range ids {
		s.pending[id] = struct{}{}
	}
	return s.state()
}

// state states one write of what is pending, unless a write is unanswered.
func (s *statusSender) state() bool {
	if !s.synced || s.flight != nil {
		return true
	}
	ids := make([]uint64, 0, len(s.pending))
	for id := range s.pending {
		if _, left := s.left[id]; !left {
			ids = append(ids, id)
		}
	}
	clear(s.pending)
	slices.Sort(ids)
	var statuses []apigen.StatusVersion
	for _, id := range ids {
		statuses = append(statuses, s.store.StatusesAbove(id, s.held[id])...)
	}
	if len(statuses) == 0 {
		return true
	}
	write := apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES, Mutations: make([]apigen.Mutation, len(statuses))}
	for i := range statuses {
		write.Mutations[i] = apigen.InstanceStatusMutationOf(statuses[i].Version, statuses[i].Status)
	}
	slog.InfoContext(s.out.ctx, fmt.Sprintf("stating %d statuses to the primary", len(statuses)))
	seq, sent := s.out.stateWrite(write, nil)
	s.seq, s.flight = seq, statuses
	return sent
}

// answered takes the reply of the write in flight and states what is
// pending. The primary holds the statuses of a write it made. A write
// refused for an instance this node does not run is stated again without
// the statuses of that instance. Any other refusal is an error that ends
// the session: the next session starts from the versions its snapshot
// states.
func (s *statusSender) answered(reply *apigen.NodeWriteReply) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.flight == nil || reply.Seq != s.seq {
		return fmt.Errorf("the primary answered write %d, and write %d is the one stated", reply.Seq, s.seq)
	}
	flight := s.flight
	s.flight = nil
	if !reply.Refused.Present {
		for i := range flight {
			s.held[flight[i].Status.InstanceID] = flight[i].Version
		}
		s.state()
		return nil
	}
	access := reply.Refused.Value.Rejection.Value.Access
	if access == nil || len(access.Items) == 0 {
		return fmt.Errorf("the primary refused a write of %d statuses: %+v", len(flight), reply.Refused.Value.Rejection.Value)
	}
	for _, item := range access.Items {
		if int(item.Mutation) >= len(flight) {
			return fmt.Errorf("the primary refused mutation %d of a write of %d statuses", item.Mutation, len(flight))
		}
		id := flight[item.Mutation].Status.InstanceID
		slog.WarnContext(s.out.ctx, "the primary refused a status of an instance this node does not run", "instance_id", id)
		s.left[id] = struct{}{}
	}
	for i := range flight {
		s.pending[flight[i].Status.InstanceID] = struct{}{}
	}
	s.state()
	return nil
}

// statusPushLoop hands the sender of a session the instances whose status
// the reconciler reported. The instances that changed before the session
// are in its snapshot.
func (c *Core) statusPushLoop(ctx context.Context, statuses *statusSender) {
	for {
		select {
		case <-ctx.Done():
			return
		case <-c.statusWake:
			if !statuses.changed(c.takeStatusesPending()) {
				return
			}
		}
	}
}
