package state

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"slices"
	"sync"
	"sync/atomic"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type Engine struct {
	Mu sync.Mutex

	q         *pq.Queries
	fold      *projection.Fold
	trees     *Trees
	scheduler scheduler

	OnFatal func(context.Context, error)

	subscribers []*subscriber
	closed      bool

	// last and seal are the number and the seal of the last block on disk.
	// The engine's goroutine edits them under the write lock.
	last int64
	seal apigen.BlockSeal
	// self is the node of the primary: the author of what the primary writes
	// of its own accord. It is 0 until the first start has written the node.
	self atomic.Uint64
	// now is the clock. An operation reads it once.
	now func() time.Time
	// cutAfter is for tests: a block is cut once it holds that many
	// operations that wrote.
	cutAfter int

	ops       chan queued
	closeOnce sync.Once
	exited    chan struct{}
}

func Open(dbPath string) *Engine {
	s := &Engine{
		q: pq.Open(dbPath), fold: projection.NewFold(), trees: newTrees(),
		now: time.Now, ops: make(chan queued), exited: make(chan struct{}),
	}
	s.q.OnStorageFailure(s.fatal)
	ctx := context.Background()
	last, seal, err := s.q.LastSeal(ctx)
	if err != nil {
		panic(fmt.Sprintf("reading the last block: %v", err))
	}
	s.last, s.seal = last, seal
	self, err := s.q.PrimaryNodeID(ctx)
	if err != nil {
		panic(fmt.Sprintf("reading the node of the primary: %v", err))
	}
	s.self.Store(self)
	if err := seedProjection(ctx, s.q, s.fold, last); err != nil {
		panic(fmt.Sprintf("building the node projection tree: %v", err))
	}
	if err := s.trees.seed(ctx, s.q, last); err != nil {
		panic(fmt.Sprintf("building the state trees: %v", err))
	}
	s.trees.rebuilt = false
	s.scheduler = newScheduler(last, s.fold)
	go s.run()
	return s
}

func (s *Engine) Close() error {
	s.closeOnce.Do(func() { close(s.ops) })
	<-s.exited
	s.Mu.Lock()
	defer s.Mu.Unlock()
	s.closed = true
	for _, sub := range slices.Clone(s.subscribers) {
		sub.drop()
	}
	return s.q.Close()
}

func (s *Engine) Queries() *pq.Queries { return s.q }

// LastBlockSeq is the number of the last block on disk. A caller reads it
// under the write lock: in the read of Subscribe or in View.
func (s *Engine) LastBlockSeq() int64 { return s.last }

// Self is the primary as an author: its node. What the primary writes of its
// own accord, and not on behalf of a user or of another node, is written by
// it.
func (s *Engine) Self() apigen.Author { return apigen.NodeAuthor(s.self.Load()) }

func (s *Engine) fatal(ctx context.Context, err error) {
	if s.OnFatal != nil {
		s.OnFatal(ctx, err)
		return
	}
	slog.ErrorContext(ctx, "storage failed, or a block failed after an operation edited state; stopping so the next start rebuilds from the tables", "err", err)
	os.Exit(1)
}
