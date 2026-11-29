package state

import (
	"context"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type WriteUpdate = apigen.CoreWriteUpdate

type Mutate func(q *pq.Queries, u *WriteUpdate) error

type UpdateTrigger func(ctx context.Context, q *pq.Queries, update *WriteUpdate) error

func (s *Service) RegisterUpdateTrigger(trigger UpdateTrigger) {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	s.updateTriggers = append(s.updateTriggers, trigger)
}

// Commit runs one write. A mutate that returns an error must not have called
// q.Apply: the tables roll back and the projection tree does not. An error
// after mutate returned, from a trigger or from storage, stops the process.
func (s *Service) Commit(ctx context.Context, preLockValidate func(*pq.Queries) error, mutate Mutate) error {
	if preLockValidate != nil {
		if err := preLockValidate(s.q); err != nil {
			return err
		}
	}
	s.Mu.Lock()
	defer s.Mu.Unlock()
	var update *WriteUpdate
	mutated := false
	err := s.q.Tx(ctx, func(q *pq.Queries) error {
		q.OnApply(s.foldApplied)
		previous, err := q.GetGlobalSeq(ctx)
		if err != nil {
			return err
		}
		seq := previous + 1
		update = &WriteUpdate{Seq: seq}
		if err := mutate(q, update); err != nil {
			return err
		}
		mutated = true
		for _, trigger := range s.updateTriggers {
			if err := trigger(ctx, q, update); err != nil {
				return err
			}
		}
		if update.IsEmpty() {
			update = nil
			return nil
		}
		if err := q.InsertWriteEvent(ctx, update); err != nil {
			return err
		}
		return q.SetGlobalSeq(ctx, seq)
	})
	if err != nil {
		if mutated {
			s.fatal(ctx, err)
		}
		return err
	}
	if update != nil {
		s.notifyLocked(ctx, *update)
	}
	return nil
}
