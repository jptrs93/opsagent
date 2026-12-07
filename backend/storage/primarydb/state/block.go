package state

import (
	"context"
	"database/sql"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// Block is what the engine writes to disk at one cut: the events of the
// operations that ran since the cut before. Its transaction is opened by the
// first of them, which is when the clock is read, and committed when the
// block is finalised.
type Block struct {
	engine *Engine
	tx     *sql.Tx
	q      *pq.Queries
	w      *pq.BlockWriter

	// now is the time of the block: its one reading of the clock.
	now time.Time

	// applied, schedule and changes belong to the operation that is
	// running. applied is what the author whose events are open has
	// applied: the operation, and then the scheduler. changes is the entity
	// writes of the operation with the entity before each, which the rules
	// of the primary read.
	applied  []apigen.Applied
	schedule []uint64
	changes  []*Change

	// results is the callers to answer once the block is on disk: one for
	// each operation that wrote.
	results []chan error
}

// shouldFinalise reports whether the block is cut now. Every block is cut
// after its first operation.
func (b *Block) shouldFinalise() bool { return len(b.results) >= b.engine.cutAfter }

// Seq is the number of the block. Every operation of a block writes at it.
func (b *Block) Seq() int64 { return b.w.Seq() }

// Now is the time of the block: the one reading of the clock that every
// write of the block is of.
func (b *Block) Now() time.Time { return b.now }

// Trees is the state trees with the indexes the engine folds beside them, as
// the operations before this one left them. An operation reads them and lays
// a delta of its own over the indexes of the laws; the trees take the
// mutations of an operation when it returns.
func (b *Block) Trees() *Trees { return b.engine.trees }

// Group states the operation group of the write. An operation that is the
// pathway of a group states it before its first mutation.
func (b *Block) Group(group apigen.OperationGroup) { b.w.Group(group) }

// Schedule has the scheduler's rules look at these deployments when the
// operation returns, beside the deployments its mutations name.
func (b *Block) Schedule(deploymentIDs ...uint64) {
	b.schedule = append(b.schedule, deploymentIDs...)
}

// Apply appends mutations to the events of the operation, writes their rows
// to the tables inside the block's transaction, and applies them to the node
// projection tree the engine holds in memory. It returns each mutation with
// the version the write made and the metadata the entity now holds. The
// reducer marks the view state when the operation returns, and the state
// trees take the mutations then.
func (b *Block) Apply(ctx context.Context, ms ...pq.Mutation) []apigen.Applied {
	applied := b.w.Apply(ctx, ms...)
	b.applied = append(b.applied, applied...)
	b.engine.foldApplied(ctx, b.q, b.Seq(), applied)
	return applied
}

// endEvents closes the events of the author who is writing and returns what
// it applied.
func (b *Block) endEvents(ctx context.Context) []apigen.Applied {
	b.w.End(ctx)
	applied := b.applied
	b.applied = nil
	b.engine.treesApplied(ctx, b.q, applied)
	return applied
}
