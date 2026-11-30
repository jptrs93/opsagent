package state

import (
	"context"
	"database/sql"
	"errors"
	"log/slog"
	"slices"
	"sync"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const SubscriberBuffer = 1_000

type updateHandler struct {
	notify func(context.Context, WriteUpdate)
	drop   func()
}

func Subscribe[S, T any](s *Service, read func() S, project func(WriteUpdate) (T, bool)) (S, chan T, func()) {
	ch := make(chan T, SubscriberBuffer)
	handler := &updateHandler{}
	handler.drop = sync.OnceFunc(func() {
		s.onUpdate = slices.DeleteFunc(s.onUpdate, func(h *updateHandler) bool { return h == handler })
		close(ch)
	})
	handler.notify = func(ctx context.Context, u WriteUpdate) {
		item, send := project(u)
		if !send {
			return
		}
		select {
		case ch <- item:
		default:
			slog.ErrorContext(ctx, "state subscriber overflowed; closing its channel")
			handler.drop()
		}
	}
	s.Mu.Lock()
	defer s.Mu.Unlock()
	snapshot := read()
	if !s.closed {
		s.onUpdate = append(s.onUpdate, handler)
	}
	return snapshot, ch, func() {
		s.Mu.Lock()
		defer s.Mu.Unlock()
		handler.drop()
	}
}

func (s *Service) SubscribeUpdates() (chan WriteUpdate, func()) {
	_, ch, unsubscribe := Subscribe(s, func() struct{} { return struct{}{} }, func(u WriteUpdate) (WriteUpdate, bool) { return u, true })
	return ch, unsubscribe
}

func (s *Service) MustFetchScheduledSnapshotAndSubscribe(predicate storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func()) {
	ctx := context.Background()
	q := s.q
	return Subscribe(s, func() []apigen.InstanceState {
		return liveScheduledStates(q, predicate)
	}, func(u WriteUpdate) ([]apigen.InstanceState, bool) {
		var out []apigen.InstanceState
		for _, id := range affectedInstanceIDs(u) {
			state, err := q.GetInstanceState(ctx, id)
			if errors.Is(err, sql.ErrNoRows) {
				state, err = q.PrunedInstanceState(ctx, &u, id)
			}
			if err != nil || state == nil {
				continue
			}
			if predicate == nil || predicate(*state) {
				out = append(out, *state)
			}
		}
		return out, len(out) > 0
	})
}

func (s *Service) FetchScheduledSnapshot(predicate storage.InstancePredicate) []apigen.InstanceState {
	return liveScheduledStates(s.q, predicate)
}

func (s *Service) notifyLocked(ctx context.Context, update WriteUpdate) {
	for _, handler := range slices.Clone(s.onUpdate) {
		handler.notify(ctx, update)
	}
}

func affectedInstanceIDs(u WriteUpdate) []uint64 {
	seen := map[uint64]bool{}
	var ids []uint64
	add := func(id uint64) {
		if !seen[id] {
			seen[id] = true
			ids = append(ids, id)
		}
	}
	for _, m := range u.Mutations {
		switch m.Type() {
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE, apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
			add(m.EntityID())
		}
	}
	slices.Sort(ids)
	return ids
}

func liveScheduledStates(q *pq.Queries, predicate storage.InstancePredicate) []apigen.InstanceState {
	states, err := q.ListLiveInstanceStates(context.Background())
	if err != nil {
		panic(err)
	}
	out := make([]apigen.InstanceState, 0, len(states))
	for _, state := range states {
		if predicate == nil || predicate(state) {
			out = append(out, state)
		}
	}
	return out
}
