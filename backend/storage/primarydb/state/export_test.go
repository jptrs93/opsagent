package state

import (
	"math"
	"time"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const DrainTimeout = drainTimeout

// SetClock replaces the clock of the engine. The operations after it read
// the new one.
func (s *Engine) SetClock(now func() time.Time) {
	<-s.QueueOperation(s.Self(), func(*pq.Queries, *Block) { s.now = now })
}

// HoldCut(true) leaves the block open after an operation, where the engine
// cuts one after each: the operations queued after it are in one block, and
// HoldCut(false) cuts it. The engine holds the write lock and the
// transaction of the block in between, so a caller queues with
// QueueOperation, does not wait for the answer of an operation that wrote,
// and reads nothing from the store until the cut.
func (s *Engine) HoldCut(held bool) {
	<-s.QueueOperation(s.Self(), func(*pq.Queries, *Block) {
		s.cutAfter = 0
		if held {
			s.cutAfter = math.MaxInt
		}
	})
}

// HoldBarrier makes every decision wait: a node that reported nothing
// applied has routes that changed after any block.
func (s *Engine) HoldBarrier(held bool) {
	<-s.QueueOperation(s.Self(), func(*pq.Queries, *Block) {
		if held {
			s.scheduler.routeChanged[0], s.scheduler.applied[0] = math.MaxInt64, 0
		} else {
			delete(s.scheduler.routeChanged, 0)
			delete(s.scheduler.applied, 0)
		}
	})
}

func (s *Engine) BootTime() time.Time {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	return s.scheduler.bootTime
}

var ValidateVolumeHolder = validateVolumeHolder
