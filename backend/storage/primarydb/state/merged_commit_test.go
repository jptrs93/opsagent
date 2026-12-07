package state

import (
	"context"
	"fmt"
	"path/filepath"
	"runtime"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func TestMergedCommitConditionallyStoresABlock(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	ctx := context.Background()
	node := testNode(s, "primary")
	before := erru.Must(s.q.LastBlockSeq(ctx))
	sub, unsub := subscribePublished(s)
	defer unsub()
	setNodeObservedStatusForTest(s, node.Identifier, true, time.Now())
	observed := <-sub
	if len(mutationsOfBlock(observed.Block)) != 1 || !observed.Has(apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS) || observed.Core.Present || observed.BlockSeq != before+1 {
		t.Fatalf("observed-only publication: %+v", observed.Block)
	}
	assertBlockMatchesLog(t, s, observed)
	if erru.Must(s.q.LastBlockSeq(ctx)) != before+1 {
		t.Fatal("observed-only write did not make a block")
	}
	err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if b.Seq() != before+2 {
			t.Errorf("candidate = %d, want %d", b.Seq(), before+2)
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	if erru.Must(s.q.LastBlockSeq(ctx)) != before+1 {
		t.Fatal("a write that applied nothing made a block")
	}
	select {
	case <-sub:
		t.Fatal("a write that applied nothing published")
	default:
	}
	createSpaceForTest(s, "next")
	if block := <-sub; block.BlockSeq != before+2 || block.Reported.Present {
		t.Fatalf("next core block = %d", block.BlockSeq)
	}
}

func TestMergedReadThenWriteConcurrentWithSessionCommits(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	ctx := context.Background()
	node := testNode(s, "primary")
	before := erru.Must(s.q.LastBlockSeq(ctx))
	const writes = 80
	start := make(chan struct{})
	failures := make(chan error, 2)
	var wg sync.WaitGroup
	wg.Add(2)
	go func() {
		defer wg.Done()
		<-start
		for i := 0; i < writes; i++ {
			err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
				runtime.Gosched()
				status, err := connectionStatusForTest(ctx, q, node.Identifier, true, time.Now())
				if err != nil {
					return err
				}
				write, err := q.NextNodeObservedStatus(ctx, status)
				if err != nil {
					return err
				}
				b.Apply(ctx, write)
				return nil
			})
			if err != nil {
				failures <- err
				return
			}
		}
	}()
	go func() {
		defer wg.Done()
		<-start
		for i := 0; i < writes; i++ {
			id := fmt.Sprintf("session-%d", i)
			err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
				entityID, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION)
				if err != nil {
					return err
				}
				b.Apply(ctx, pq.AgentSessionMutation(pq.Create, entityID, &apigen.AgentSession{SessionID: id, UserID: 1, Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING}))
				return nil
			})
			if err != nil {
				failures <- err
				return
			}
		}
	}()
	close(start)
	wg.Wait()
	close(failures)
	for err := range failures {
		t.Error(err)
	}
	if erru.Must(s.q.LastBlockSeq(ctx)) != before+2*writes {
		t.Fatal("every session and observation write must make one block")
	}
	sessions, err := s.q.ListAgentSessionsForUser(context.Background(), 1)
	if err != nil || len(sessions) != writes {
		t.Fatalf("sessions=%d err=%v", len(sessions), err)
	}
	for _, row := range sessions {
		if row.Meta.BlockSeq() <= before {
			t.Fatalf("session %s carries block %d, before the run started", row.SessionID, row.Meta.BlockSeq())
		}
	}
	if len(erru.Must(s.q.ListNodeObservedStatusHistorySince(context.Background(), node.ID, time.Time{}))) != writes {
		t.Fatal("observation history lost writes")
	}
}
