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

func (s *Service) Commit(ctx context.Context, preLockValidate func(*pq.Queries) error, mutate Mutate) error {
	if preLockValidate != nil {
		if err := preLockValidate(s.q); err != nil {
			return err
		}
	}
	s.Mu.Lock()
	defer s.Mu.Unlock()
	var update *WriteUpdate
	err := s.q.Tx(ctx, func(q *pq.Queries) error {
		previous, err := q.GetGlobalSeq(ctx)
		if err != nil {
			return err
		}
		seq := previous + 1
		update = &WriteUpdate{Seq: seq}
		if err := mutate(q, update); err != nil {
			return err
		}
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
		return err
	}
	if update != nil {
		s.notifyLocked(ctx, *update)
	}
	return nil
}
