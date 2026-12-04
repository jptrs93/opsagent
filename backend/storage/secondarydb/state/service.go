package state

import (
	"context"
	"fmt"
	"slices"
	"sync"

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

	// scheduled holds the authoritative runtime view per instance id:
	// assignment row, pinned deployment version, and latest status. Live instances
	// only — a finalized instance is removed, and every consumer that reconciles
	// or routes depends on that.
	scheduled map[uint64]*apigen.InstanceState
	// statuses counts the statuses of each instance.
	statuses    map[uint64]statusCount
	subscribers []*subscriber
	closed      bool

	// q is the SQL layer: every query — sqlc-generated or hand-written —
	// is a method on it. Service owns the cache, locking, and notification.
	q *sq.Queries
}

// statusCount is where the statuses of an instance stand. The next status
// the node writes takes the version after version. With stored, version is
// that of the last status row, and 0 is a row with no number. Without it
// the node holds no status of the instance, and version is the one the
// primary stated it holds.
type statusCount struct {
	version uint32
	stored  bool
}

func Open(dbPath string) *Service {
	s := &Service{
		q:         sq.Open(dbPath),
		scheduled: make(map[uint64]*apigen.InstanceState),
		statuses:  make(map[uint64]statusCount),
	}
	s.loadLocalInstanceCache()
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

// persistStatus durably appends a status row as the next version of its
// instance, panicking on failure per the storage error policy.
func (s *Service) persistStatus(ctx context.Context, st *apigen.InstanceStatus) {
	version := s.statuses[st.InstanceID].version + 1
	params := instanceStatusProtoToInsertParams(st)
	params.Version = int64(version)
	if err := s.q.InsertInstanceStatus(ctx, params); err != nil {
		panic(fmt.Sprintf("InsertInstanceStatus: %v", err))
	}
	s.statuses[st.InstanceID] = statusCount{version: version, stored: true}
}

func (s *Service) loadLocalInstanceCache() {
	s.mu.Lock()
	defer s.mu.Unlock()
	// The durable assignment source is local_scheduled_instance_cache. Each
	// blob is a full InstanceState with its pinned deployment version.
	rows := erru.Must(s.q.ListLocalInstanceCache(context.Background()))
	for _, row := range rows {
		state, err := apigen.DecodeInstanceState(row.Blob)
		if err != nil {
			panic(fmt.Sprintf("decode local instance %d: %v", row.InstanceID, err))
		}
		cp := *state
		s.scheduled[cp.Instance.ID] = &cp
	}
	// Prefer durable local status rows over the watermark embedded in the assignment blob.
	statuses := erru.Must(s.q.ListLatestInstanceStatuses(context.Background()))
	for _, row := range statuses {
		st := instanceStatusRowToProto(row)
		s.statuses[st.InstanceID] = statusCount{version: uint32(row.Version), stored: true}
		if state, ok := s.scheduled[st.InstanceID]; ok {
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
func (s *Service) MustApplyAssignments(items []apigen.InstanceState, present map[uint64]struct{}, kvs map[string][]byte, tree *projection.Stored) []uint64 {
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
			if item.Instance.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
				if err := q.DeleteLocalInstanceCache(ctx, int64(item.Instance.ID)); err != nil {
					return fmt.Errorf("DeleteLocalInstanceCache: %w", err)
				}
				continue
			}
			if err := q.UpsertLocalInstanceCache(ctx, sq.UpsertLocalInstanceCacheParams{InstanceID: int64(item.Instance.ID), Blob: item.Encode()}); err != nil {
				return fmt.Errorf("UpsertLocalInstanceCache: %w", err)
			}
		}
		for _, id := range stale {
			if err := q.DeleteLocalInstanceCache(ctx, int64(id)); err != nil {
				return fmt.Errorf("DeleteLocalInstanceCache: %w", err)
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
		if item.Instance.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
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

func (s *Service) MustFinalizeInstancesAbsent(present map[uint64]struct{}) []uint64 {
	return s.MustApplyAssignments(nil, present, nil, nil)
}

// finalizeLocked removes an instance from the cache, publishing a FINALIZED
// state on the way out so the operator tears the workload down rather than
// merely forgetting about it. The row is already gone. Caller must hold s.mu.
func (s *Service) finalizeLocked(state *apigen.InstanceState) {
	id := state.Instance.ID
	cp := *state
	cp.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
	if existing := s.scheduled[id]; existing != nil && !cp.Status.Present {
		cp.Status = existing.Status
	}
	s.scheduled[id] = &cp
	s.notifyInstanceLocked(id)
	delete(s.scheduled, id)
}

// AdoptStatusVersion takes the version the primary holds of the statuses of
// an instance. When the last status here has no number, or a number below
// the primary's, it becomes the version after the primary's: the node lost
// the count, and reports the status it has as the next one. A node with no
// status of the instance counts on from the primary's version.
func (s *Service) AdoptStatusVersion(instanceID uint64, held uint32) {
	s.mu.Lock()
	defer s.mu.Unlock()
	count := s.statuses[instanceID]
	if !count.stored {
		s.statuses[instanceID] = statusCount{version: held}
		return
	}
	if count.version != 0 && count.version >= held {
		return
	}
	if err := s.q.RenumberInstanceStatus(context.Background(), sq.RenumberInstanceStatusParams{
		InstanceID: int64(instanceID), Version: int64(count.version), Next: int64(held + 1),
	}); err != nil {
		panic(fmt.Sprintf("RenumberInstanceStatus: %v", err))
	}
	s.statuses[instanceID] = statusCount{version: held + 1, stored: true}
}

// StatusesAbove lists the statuses of an instance with a version above the
// given one, in order of version.
func (s *Service) StatusesAbove(instanceID uint64, version uint32) []apigen.StatusVersion {
	s.mu.Lock()
	defer s.mu.Unlock()
	if count := s.statuses[instanceID]; !count.stored || count.version <= version {
		return nil
	}
	rows := erru.Must(s.q.ListInstanceStatusesAbove(context.Background(), sq.ListInstanceStatusesAboveParams{
		InstanceID: int64(instanceID),
		Version:    int64(version),
	}))
	out := make([]apigen.StatusVersion, 0, len(rows))
	for _, r := range rows {
		out = append(out, apigen.StatusVersion{Version: uint32(r.Version), Status: *instanceStatusRowToProto(r)})
	}
	return out
}
