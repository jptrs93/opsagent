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

type subscriber struct {
	notify func(context.Context, *Commit)
	drop   func()
}

// Subscribe reads a snapshot and then receives every block after it, with no
// gap: read and each project run under the write lock, where s.Trees() and
// s.Projection() are as the block left them. project turns a block into what
// the subscriber is sent, and reports whether anything is sent for it. A
// subscriber that does not keep up has its channel closed.
func Subscribe[S, T any](s *Engine, read func() S, project func(*Commit) (T, bool)) (S, chan T, func()) {
	ch := make(chan T, SubscriberBuffer)
	sub := &subscriber{}
	sub.drop = sync.OnceFunc(func() {
		s.subscribers = slices.DeleteFunc(s.subscribers, func(o *subscriber) bool { return o == sub })
		close(ch)
	})
	sub.notify = func(ctx context.Context, c *Commit) {
		item, send := project(c)
		if !send {
			return
		}
		select {
		case ch <- item:
		default:
			slog.ErrorContext(ctx, "state subscriber overflowed; closing its channel")
			sub.drop()
		}
	}
	s.Mu.Lock()
	defer s.Mu.Unlock()
	snapshot := read()
	if !s.closed {
		s.subscribers = append(s.subscribers, sub)
	}
	return snapshot, ch, func() {
		s.Mu.Lock()
		defer s.Mu.Unlock()
		sub.drop()
	}
}

// SubscribeBlocks receives every block from now on.
func SubscribeBlocks(s *Engine) (chan *apigen.Block, func()) {
	_, ch, unsubscribe := Subscribe(s, func() struct{} { return struct{}{} }, func(c *Commit) (*apigen.Block, bool) { return c.Block, true })
	return ch, unsubscribe
}

func (s *Engine) MustFetchScheduledSnapshotAndSubscribe(predicate storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func()) {
	ctx := context.Background()
	q := s.q
	return Subscribe(s, func() []apigen.InstanceState {
		return liveScheduledStates(q, predicate)
	}, func(c *Commit) ([]apigen.InstanceState, bool) {
		var out []apigen.InstanceState
		for _, id := range affectedInstanceIDs(c.Block) {
			state, err := q.GetInstanceState(ctx, id)
			if errors.Is(err, sql.ErrNoRows) {
				state, err = q.PrunedInstanceState(ctx, c.Block, id)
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

func (s *Engine) FetchScheduledSnapshot(predicate storage.InstancePredicate) []apigen.InstanceState {
	return liveScheduledStates(s.q, predicate)
}

func affectedInstanceIDs(b *apigen.Block) []uint64 {
	seen := map[uint64]bool{}
	var ids []uint64
	add := func(id uint64) {
		if !seen[id] {
			seen[id] = true
			ids = append(ids, id)
		}
	}
	for m := range b.Mutations() {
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
