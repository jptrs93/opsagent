package state

import (
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// Write queues op as a write of author and waits for its block. An error
// from op is the rejection of the write, which op returns before it touches
// anything.
func Write(e *Engine, author apigen.Author, op func(q *pq.Queries, b *Block) error) error {
	var rejected error
	if err := <-e.QueueOperation(author, func(q *pq.Queries, b *Block) {
		if e.trees.authorLocked(author) {
			rejected = apigen.InvalidAuthTokenErr
			return
		}
		rejected = op(q, b)
	}); err != nil {
		return err
	}
	return rejected
}
