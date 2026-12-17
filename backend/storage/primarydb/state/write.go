package state

import (
	"context"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// WriteOperation is one write as the engine runs it, on the engine's
// goroutine and not on the caller's. It validates first and, if the write is
// rejected, returns having touched nothing: the rejection is a variable the
// caller captured, and the engine does not see it. Past validation it appends
// to the block and updates the state held in memory, and nothing after that
// point fails.
type WriteOperation func(q *pq.Queries, b *Block)

// Commit is one block as a subscriber receives it: the block, and what it
// changed in the state the engine holds in memory. Changes is the leaves of
// the state trees it changed. After a rebuild of the trees there is no list
// of changes and every holder takes its scope again. Projection is what the
// block changed in the node projection tree, for each node that takes it.
type Commit struct {
	Block *apigen.Block
	// LogBytes is the size of the write log up to the block.
	LogBytes   int64
	Changes    []statetree.Change
	Projection projection.Changes
}

type queued struct {
	author apigen.Author
	op     WriteOperation
	result chan error
}

// QueueOperation hands op to the engine as a write of author. The channel
// answers once the block that holds the operation's events is on disk. The
// error is a failure of the store and never a rejection. Nothing is queued
// after Close.
func (s *Engine) QueueOperation(author apigen.Author, op WriteOperation) <-chan error {
	result := make(chan error, 1)
	s.ops <- queued{author: author, op: op, result: result}
	return result
}

// run takes one operation at a time and runs it in the open block. When the
// block is finalised it is sealed and its transaction commits, which is the
// sync, and then the block is published and its callers answered. An
// operation that wrote nothing, a rejected one or one with nothing to do, is
// answered at once and does not wait for the cut. A failure stops the
// process.
func (s *Engine) run() {
	defer close(s.exited)
	ctx := context.Background()
	b := &Block{engine: s}
	for next := range s.ops {
		ioErr := s.processWriteOperation(ctx, b, next)
		if ioErr == nil && !b.shouldFinalise() {
			continue
		}
		var sealed *apigen.Block
		if ioErr == nil && !b.w.Empty() {
			sealed, ioErr = b.w.Seal(ctx)
		}
		if ioErr == nil && sealed != nil && s.Follower != nil {
			ioErr = s.Follower.Prepare(ctx, sealed)
		}
		if ioErr == nil {
			ioErr = b.tx.Commit()
		}
		if ioErr != nil {
			if b.tx != nil {
				b.tx.Rollback()
			}
			s.fatal(ctx, ioErr)
		} else if sealed != nil {
			s.head = Head{Block: sealed.Meta(), LogBytes: s.head.LogBytes + b.w.Bytes()}
			if s.Follower != nil {
				if err := s.Follower.Committed(ctx); err != nil {
					s.fatal(ctx, err)
				}
			}
			s.publishLocked(ctx, sealed)
		}
		s.Mu.Unlock()
		for _, result := range b.results {
			result <- ioErr
		}
		b = &Block{engine: s}
	}
}

// processWriteOperation runs one operation in the block: it opens the
// block's transaction and reads the clock if this is its first operation,
// runs the operation as the events of its author, and then the scheduler's
// rules as the events of the primary. An operation that wrote nothing is answered here; any other
// is left on the block to be answered at the cut. The error is a failure of
// the store.
func (s *Engine) processWriteOperation(ctx context.Context, b *Block, next queued) error {
	if b.tx == nil {
		s.Mu.Lock()
		var err error
		if b.tx, b.q, err = s.q.Begin(ctx); err != nil {
			b.results = append(b.results, next.result)
			return err
		}
		b.now = s.now()
		b.w = b.q.OpenBlock(s.head.Block, b.now.UnixMilli())
	}
	b.schedule, b.changes = nil, nil
	at := b.now.UnixMilli()
	b.w.Begin(next.author.Header(at))
	next.op(b.q, b)
	written := b.endEvents(ctx)
	b.w.Begin(s.Self().Header(at))
	s.challengesReady(ctx, b.q, b, written)
	s.invitesUsed(ctx, b.q, b, written)
	s.attemptsSuperseded(ctx, b.q, b, written)
	s.nodeEvicted(ctx, b.q, b)
	s.reconcile(ctx, b.q, b, written)
	scheduled := b.endEvents(ctx)
	if len(written)+len(scheduled) == 0 {
		next.result <- nil
		return nil
	}
	b.results = append(b.results, next.result)
	return nil
}

// publishLocked hands a block that is on disk to every subscriber, with what
// it changed in the state trees and in the node projection tree.
func (s *Engine) publishLocked(ctx context.Context, sealed *apigen.Block) {
	changes := s.trees.Forest.Take()
	projected := s.fold.Take()
	s.scheduler.routesChanged(s.fold, projected, sealed.BlockSeq)
	commit := &Commit{Block: sealed, LogBytes: s.head.LogBytes, Changes: changes, Projection: projected}
	for _, sub := range slices.Clone(s.subscribers) {
		sub.notify(ctx, commit)
	}
}
