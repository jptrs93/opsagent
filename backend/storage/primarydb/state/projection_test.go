package state

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"path/filepath"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func memberNodeMutation(ctx context.Context, q *pq.Queries, b *Block, identifier string) (pq.Mutation, error) {
	row, err := q.NewNode(ctx, apigen.Node{Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
		Operator: apigen.NodeOperator{Name: identifier, EnrolledTime: apigen.TimeOf(time.UnixMilli(b.Now().UnixMilli()))},
		Reported: apigen.NodeReported{Identifier: identifier, UnderlayAddress: apigen.IpAddress{Value: apigen.IpAddressValueOneof{Ipv4: &apigen.IPv4Address{Octets: []byte{10, 0, 0, 9}}}}}})
	if err != nil {
		return pq.Mutation{}, err
	}
	return pq.NodeMutation(pq.Create, &row.Event.Value), nil
}

func openForContract(t *testing.T) (*Engine, *error) {
	t.Helper()
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { s.Close() })
	fatal := new(error)
	s.OnFatal = func(_ context.Context, err error) { *fatal = err }
	return s, fatal
}

func TestProjectionFollowsCommits(t *testing.T) {
	s, fatal := openForContract(t)
	ctx := context.Background()
	node := testNode(s, "member")
	tree := s.Projection().Tree()
	if _, ok := tree.Leaf(projection.Path{projection.BranchNodeExclusive, node.ID, projection.NodeSelf}); !ok {
		t.Fatal("a member node has no entry of its own")
	}
	if _, ok := tree.Leaf(projection.Path{projection.BranchNodeExclusive, node.ID, projection.NodeScope}); !ok {
		t.Fatal("a member node has no scope")
	}
	dep := mustCreateDeploymentForNode(s, apigen.Context{Ctx: ctx, User: &apigen.User{ID: 1}}, defaultSpaceID, "app", node.ID, nonEmptySpec())
	live, err := projection.Live(tree, node.ID)
	if err != nil || len(live.Live) != 1 || live.Live[0].DeploymentID != dep.Deployment.ID || live.Live[0].VolumeID != dep.Deployment.ID {
		t.Fatalf("live deployments of the node = %+v, %v", live, err)
	}
	if err := s.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
	if *fatal != nil {
		t.Fatalf("a successful commit reported %v", *fatal)
	}
}

func TestMutateErrorBeforeApplyTouchesNothing(t *testing.T) {
	s, fatal := openForContract(t)
	ctx := context.Background()
	testNode(s, "member")
	before := s.Projection().Tree().Root()
	seq := erru.Must(s.q.LastBlockSeq(ctx))
	refused := errors.New("refused by validation")
	err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := memberNodeMutation(ctx, q, b, "second"); err != nil {
			return err
		}
		return refused
	})
	if !errors.Is(err, refused) {
		t.Fatalf("commit = %v", err)
	}
	if *fatal != nil {
		t.Fatalf("an operation that rejected before its first apply stopped the process: %v", *fatal)
	}
	if s.Projection().Tree().Root() != before || erru.Must(s.q.LastBlockSeq(ctx)) != seq {
		t.Fatal("a refused write changed the tree or made a block")
	}
	if err := s.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestQueuedOperationsRunInOrderAndAnswerOnceWritten(t *testing.T) {
	s, fatal := openForContract(t)
	ctx := context.Background()
	start := erru.Must(s.q.LastBlockSeq(ctx))
	var seqs []int64
	var answers []<-chan error
	for i := range 3 {
		answers = append(answers, s.QueueOperation(s.Self(), func(q *pq.Queries, b *Block) {
			m, err := memberNodeMutation(ctx, q, b, fmt.Sprintf("member-%d", i))
			if err != nil {
				t.Error(err)
				return
			}
			seqs = append(seqs, b.Seq())
			b.Apply(ctx, m)
		}))
	}
	for _, answer := range answers {
		if err := <-answer; err != nil {
			t.Fatal(err)
		}
	}
	if !slices.Equal(seqs, []int64{start + 1, start + 2, start + 3}) || erru.Must(s.q.LastBlockSeq(ctx)) != start+3 {
		t.Fatalf("blocks of three queued operations = %v from %d", seqs, start)
	}
	if err := <-s.QueueOperation(s.Self(), func(*pq.Queries, *Block) {}); err != nil || erru.Must(s.q.LastBlockSeq(ctx)) != start+3 {
		t.Fatalf("an operation that wrote nothing = %v", err)
	}
	if *fatal != nil {
		t.Fatal(*fatal)
	}
	if err := s.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestStorageFailureStopsTheProcess(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	s := openForTest(dbPath)
	t.Cleanup(func() { s.Close() })
	var fatal error
	s.OnFatal = func(_ context.Context, err error) { fatal = err }
	ctx := context.Background()
	raw := sqlitedb.MustOpen(dbPath)
	defer raw.Close()
	if _, err := raw.Exec(`DROP TABLE blocks`); err != nil {
		t.Fatal(err)
	}

	if _, err := s.Queries().LastBlockSeq(ctx); err == nil || fatal == nil {
		t.Fatalf("a read that failed in storage did not stop the process: err %v, fatal %v", err, fatal)
	}

	fatal = nil
	err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		m, err := memberNodeMutation(ctx, q, b, "member")
		if err != nil {
			return err
		}
		b.Apply(ctx, m)
		return nil
	})
	if err == nil || fatal == nil {
		t.Fatalf("a commit that failed in storage did not stop the process: err %v, fatal %v", err, fatal)
	}
}

func TestStorageErrorsThatDoNotStopTheProcess(t *testing.T) {
	s, fatal := openForContract(t)
	if _, err := s.Queries().GetInstance(context.Background(), 404); !errors.Is(err, sql.ErrNoRows) || *fatal != nil {
		t.Fatalf("a missing row: err %v, fatal %v", err, *fatal)
	}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := s.Queries().LastBlockSeq(ctx); err == nil || *fatal != nil {
		t.Fatalf("a caller that went away: err %v, fatal %v", err, *fatal)
	}
}

// An operation that returns an error after it applied breaks the contract.
// The engine does not see the error: the write stands and is published.
func TestAnErrorAfterApplyDoesNotUndoTheWrite(t *testing.T) {
	s, fatal := openForContract(t)
	ctx := context.Background()
	seq := erru.Must(s.q.LastBlockSeq(ctx))
	late := errors.New("validation after the write")
	err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		m, err := memberNodeMutation(ctx, q, b, "member")
		if err != nil {
			return err
		}
		b.Apply(ctx, m)
		return late
	})
	if !errors.Is(err, late) || *fatal != nil {
		t.Fatalf("write = %v, fatal %v", err, *fatal)
	}
	if erru.Must(s.q.LastBlockSeq(ctx)) != seq+1 {
		t.Fatal("the write of an operation that returned an error after it applied was not kept")
	}
	if err := s.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}
