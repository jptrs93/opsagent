package state

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"slices"
	"sync"

	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type Service struct {
	Mu sync.Mutex

	q    *pq.Queries
	fold *projection.Fold

	OnFatal func(context.Context, error)

	updateTriggers []UpdateTrigger
	onUpdate       []*updateHandler
	closed         bool
}

func Open(dbPath string) *Service {
	s := &Service{q: pq.Open(dbPath), fold: projection.NewFold()}
	ctx := context.Background()
	seq, err := s.q.GetGlobalSeq(ctx)
	if err == nil {
		err = seedProjection(ctx, s.q, s.fold, seq)
	}
	if err != nil {
		panic(fmt.Sprintf("building the node projection tree: %v", err))
	}
	return s
}

func (s *Service) Close() error {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	s.closed = true
	for _, handler := range slices.Clone(s.onUpdate) {
		handler.drop()
	}
	return s.q.Close()
}

func (s *Service) Queries() *pq.Queries { return s.q }

func (s *Service) fatal(ctx context.Context, err error) {
	if s.OnFatal != nil {
		s.OnFatal(ctx, err)
		return
	}
	slog.ErrorContext(ctx, "commit failed after it edited state; stopping so the next start rebuilds from the tables", "err", err)
	os.Exit(1)
}
