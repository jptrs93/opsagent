package state

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"os"
	"slices"
	"sync"
	"sync/atomic"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type Engine struct {
	Mu sync.Mutex

	q         *pq.Queries
	fold      *projection.Fold
	trees     *Trees
	scheduler scheduler
	// accessGen is Trees.AccessGen, readable with no lock: a holder of what
	// it derived from the grants compares it and reads the trees again when
	// it moved.
	accessGen atomic.Uint64

	OnFatal func(context.Context, error)

	subscribers []*subscriber
	closed      bool

	// last and seal are the number and the seal of the last block on disk.
	// The engine's goroutine edits them under the write lock.
	last int64
	seal apigen.BlockSeal
	// lastTime is the time of the last block: that of its last event.
	lastTime int64
	// logBytes is the size of the write log up to the last block.
	logBytes int64
	// self is the node of this machine: the author of what the primary
	// writes of its own accord.
	self uint64
	// now is the clock. An operation reads it once.
	now func() time.Time
	// cutAfter is for tests: a block is cut once it holds that many
	// operations that wrote.
	cutAfter int

	// types and laws are the rules of the group of entity writes, and
	// rules is the access rules of the grants at one Trees.AccessGen. The
	// engine's goroutine reads and edits rules.
	types       map[apigen.CoreEntityType]*Type
	laws        []Law
	compareLaws func(dirty, all error)
	rules       *authz.Rules
	rulesGen    uint64

	ops       chan queued
	closeOnce sync.Once
	exited    chan struct{}
}

// Open opens the database of a cluster as the node that has the identifier
// machineID, which the caller read from machine.id.
func Open(dbPath, machineID string) *Engine {
	s := &Engine{
		q: pq.Open(dbPath), fold: projection.NewFold(), trees: newTrees(),
		now: time.Now, ops: make(chan queued), exited: make(chan struct{}),
		types: types(), laws: stateLaws(),
	}
	s.q.OnStorageFailure(s.fatal)
	ctx := context.Background()
	last, seal, err := s.q.LastSeal(ctx)
	if err != nil {
		panic(fmt.Sprintf("reading the last block: %v", err))
	}
	s.last, s.seal = last, seal
	s.lastTime, err = s.q.BlockTime(ctx, last)
	if err != nil {
		panic(fmt.Sprintf("reading the time of the last block: %v", err))
	}
	s.logBytes, err = s.q.LogBytes(ctx)
	if err != nil {
		panic(fmt.Sprintf("reading the size of the write log: %v", err))
	}
	s.self, err = s.q.GetNodeIDByIdentifier(ctx, machineID)
	if err != nil {
		panic(fmt.Sprintf("no node of this database has the identifier %q of this machine, so the installation or the restore is incomplete: %v", machineID, err))
	}
	if err := seedProjection(ctx, s.q, s.fold, last); err != nil {
		panic(fmt.Sprintf("building the node projection tree: %v", err))
	}
	if err := s.trees.seed(ctx, s.q, last); err != nil {
		panic(fmt.Sprintf("building the state trees: %v", err))
	}
	s.accessGen.Store(s.trees.AccessGen)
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

// AccessGen is Trees.AccessGen as the last operation left it.
func (s *Engine) AccessGen() uint64 { return s.accessGen.Load() }

// LastBlockSeq is the number of the last block on disk. A caller reads it
// under the write lock: in the read of Subscribe or in View.
func (s *Engine) LastBlockSeq() int64 { return s.last }

// WriteBlocks writes the blocks from..to as the records of a file of blocks
// (pq.WriteBlocks). It takes no lock: the rows of a block on disk do not
// change.
func (s *Engine) WriteBlocks(ctx context.Context, w io.Writer, from, to, stopAtSize int64) (int64, error) {
	return s.q.WriteBlocks(ctx, w, from, to, stopAtSize)
}

// LastBlockTime is the time of the last block on disk. A caller reads it as
// it reads LastBlockSeq.
func (s *Engine) LastBlockTime() int64 { return s.lastTime }

// LogBytes is the size of the write log up to the last block on disk
// (pq.LogBytes). A caller reads it as it reads LastBlockSeq.
func (s *Engine) LogBytes() int64 { return s.logBytes }

// Heads is where each stream is after the last block on disk: the number of
// its last event. A caller reads it as it reads LastBlockSeq.
func (s *Engine) Heads() (core, reported uint64) {
	return s.seal.Core.WriteSeq, s.seal.Reported.WriteSeq
}

// BlockTime is the primary's clock at a block: the time of its last event,
// epoch ms.
func BlockTime(b *apigen.Block) int64 {
	var at int64
	for _, stream := range []*apigen.Maybe[apigen.StreamBlock]{&b.Core, &b.Reported} {
		for i := range stream.Value.Events {
			at = max(at, stream.Value.Events[i].Header.Time)
		}
	}
	return at
}

// Self is the primary as an author: its node. What the primary writes of its
// own accord, and not on behalf of a user or of another node, is written by
// it.
func (s *Engine) Self() apigen.Author { return apigen.NodeAuthor(s.self) }

func (s *Engine) fatal(ctx context.Context, err error) {
	if s.OnFatal != nil {
		s.OnFatal(ctx, err)
		return
	}
	slog.ErrorContext(ctx, "storage failed, or a block failed after an operation edited state; stopping so the next start rebuilds from the tables", "err", err)
	os.Exit(1)
}
