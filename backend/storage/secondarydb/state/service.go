package state

import (
	"context"
	"fmt"
	"slices"
	"sync"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/sq"
)

// Service is the storage layer for secondary (secondary) nodes. Its schema is
// fully independent of the primary's and holds only machine-local runtime
// state; see sq/sql/schema.sql.
type Service struct {
	mu sync.Mutex

	// scheduled holds the authoritative runtime view per scheduled instance id:
	// assignment row, pinned spec version, and latest status. Live instances
	// only — a finalized instance is removed, and every consumer that reconciles
	// or routes depends on that.
	scheduled   map[uint64]*apigen.ScheduledInstanceState
	subscribers []*subscriber
	closed      bool

	// q is the SQL layer: every query — sqlc-generated or hand-written —
	// is a method on it. Service owns the cache, locking, and notification.
	q *sq.Queries
}

func Open(dbPath string) *Service {
	s := &Service{
		q:         sq.Open(dbPath),
		scheduled: make(map[uint64]*apigen.ScheduledInstanceState),
	}
	s.loadLocalScheduledInstanceCache()
	return s
}

func (s *Service) Close() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.closed = true
	for _, sub := range s.subscribers {
		close(sub.ch)
	}
	s.subscribers = nil
	return s.q.Close()
}

// persistStatus durably appends a status row, panicking on failure per the
// storage error policy.
func (s *Service) persistStatus(ctx context.Context, st *apigen.ScheduledInstanceStatus) {
	if err := s.q.InsertScheduledInstanceStatus(ctx, scheduledInstanceStatusProtoToInsertParams(st)); err != nil {
		panic(fmt.Sprintf("InsertScheduledInstanceStatus: %v", err))
	}
}

func (s *Service) loadLocalScheduledInstanceCache() {
	s.mu.Lock()
	defer s.mu.Unlock()
	// The durable assignment source is local_scheduled_instance_cache. Each
	// blob is a full ScheduledInstanceState with its pinned spec version.
	rows := erru.Must(s.q.ListLocalScheduledInstanceCache(context.Background()))
	for _, row := range rows {
		state, err := apigen.DecodeScheduledInstanceState(row.Blob)
		if err != nil {
			panic(fmt.Sprintf("decode local scheduled instance %d: %v", row.InstanceID, err))
		}
		cp := *state
		s.scheduled[cp.Instance.ID] = &cp
	}
	// Prefer durable local status rows over the watermark embedded in the assignment blob.
	statuses := erru.Must(s.q.ListLatestScheduledInstanceStatuses(context.Background()))
	for _, row := range statuses {
		st := scheduledInstanceStatusRowToProto(row)
		if state, ok := s.scheduled[st.ScheduledInstanceID]; ok {
			state.Status = apigen.Some(*st)
		}
	}
}

// MustApplyAssignments stores items, finalises every held instance absent
// from present when present is non-nil, and writes kvs, all in one
// transaction, then updates the cache and publishes. It returns the ids it
// finalised as absent.
//
// The primary's snapshot is its complete set of assignments for this node, so
// anything held locally and absent from it is an instance the primary no longer
// knows about — and precisely because it is gone there, no FINALIZED update for it
// can ever arrive. Reconciling only on receipt would leave the assignment, its
// durable cache row, and its running workload alive across every restart.
func (s *Service) MustApplyAssignments(items []apigen.ScheduledInstanceState, present map[uint64]struct{}, kvs map[string][]byte, tree *projection.Stored) []uint64 {
	s.mu.Lock()
	defer s.mu.Unlock()
	ctx := context.Background()
	var stale []uint64
	if present != nil {
		for id := range s.scheduled {
			if _, ok := present[id]; !ok {
				stale = append(stale, id)
			}
		}
		slices.Sort(stale)
	}
	if err := s.q.Tx(ctx, func(q *sq.Queries) error {
		for i := range items {
			item := &items[i]
			if item.Instance.State == apigen.ScheduledInstanceTarget_SCHEDULED_INSTANCE_TARGET_FINALIZED {
				if err := q.DeleteLocalScheduledInstanceCache(ctx, int64(item.Instance.ID)); err != nil {
					return fmt.Errorf("DeleteLocalScheduledInstanceCache: %w", err)
				}
				continue
			}
			if err := q.UpsertLocalScheduledInstanceCache(ctx, sq.UpsertLocalScheduledInstanceCacheParams{InstanceID: int64(item.Instance.ID), Blob: item.Encode()}); err != nil {
				return fmt.Errorf("UpsertLocalScheduledInstanceCache: %w", err)
			}
		}
		for _, id := range stale {
			if err := q.DeleteLocalScheduledInstanceCache(ctx, int64(id)); err != nil {
				return fmt.Errorf("DeleteLocalScheduledInstanceCache: %w", err)
			}
		}
		for key, value := range kvs {
			if err := upsertLocalKV(ctx, q, key, value); err != nil {
				return fmt.Errorf("UpsertLocalKV %s: %w", key, err)
			}
		}
		if tree != nil {
			if err := writeProjectionTree(ctx, q, tree); err != nil {
				return fmt.Errorf("writing the projection tree: %w", err)
			}
		}
		return nil
	}); err != nil {
		panic(fmt.Sprintf("applying assignments: %v", err))
	}
	for i := range items {
		item := &items[i]
		if item.Instance.State == apigen.ScheduledInstanceTarget_SCHEDULED_INSTANCE_TARGET_FINALIZED {
			s.finalizeLocked(item)
			continue
		}
		cp := *item
		if existing := s.scheduled[cp.Instance.ID]; existing != nil && !cp.Status.Present {
			cp.Status = existing.Status
		}
		s.scheduled[cp.Instance.ID] = &cp
		s.notifyInstanceLocked(cp.Instance.ID)
	}
	for _, id := range stale {
		s.finalizeLocked(s.scheduled[id])
	}
	return stale
}

func (s *Service) MustFinalizeScheduledInstancesAbsent(present map[uint64]struct{}) []uint64 {
	return s.MustApplyAssignments(nil, present, nil, nil)
}

// finalizeLocked removes an instance from the cache, publishing a FINALIZED
// state on the way out so the operator tears the workload down rather than
// merely forgetting about it. The row is already gone. Caller must hold s.mu.
func (s *Service) finalizeLocked(state *apigen.ScheduledInstanceState) {
	id := state.Instance.ID
	cp := *state
	cp.Instance.State = apigen.ScheduledInstanceTarget_SCHEDULED_INSTANCE_TARGET_FINALIZED
	if existing := s.scheduled[id]; existing != nil && !cp.Status.Present {
		cp.Status = existing.Status
	}
	s.scheduled[id] = &cp
	s.notifyInstanceLocked(id)
	delete(s.scheduled, id)
}

func (s *Service) FetchScheduledInstanceStatusHistorySince(instanceID uint64, since time.Time) []*apigen.ScheduledInstanceStatus {
	s.mu.Lock()
	defer s.mu.Unlock()
	rows := erru.Must(s.q.ListScheduledInstanceStatusHistorySince(context.Background(), sq.ListScheduledInstanceStatusHistorySinceParams{
		ScheduledInstanceID: int64(instanceID),
		UpdatedAt:           clockToNanos(apigen.Some(since)),
	}))
	out := make([]*apigen.ScheduledInstanceStatus, 0, len(rows))
	for _, r := range rows {
		out = append(out, scheduledInstanceStatusRowToProto(r))
	}
	return out
}
