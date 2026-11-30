package state

import (
	"context"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func memberNodeMutation(ctx context.Context, q *pq.Queries, u *WriteUpdate, identifier string) (pq.Mutation, error) {
	now := time.Now()
	row, err := q.NewNode(ctx, u.Seq, now.UnixMilli(), apigen.Node{Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
		Operator: apigen.NodeOperator{Name: identifier, EnrolledTime: apigen.TimeOf(time.UnixMilli(now.UnixMilli()))},
		Reported: apigen.NodeReported{Identifier: identifier, UnderlayAddress: apigen.IpAddress{Value: apigen.IpAddressValueOneof{Ipv4: &apigen.IPv4Address{Octets: []byte{10, 0, 0, 9}}}}}})
	if err != nil {
		return pq.Mutation{}, err
	}
	return pq.NodeMutation(apigen.AuthzVerb_AUTHZ_VERB_CREATE, &row.Event), nil
}

func openForContract(t *testing.T) (*Service, *error) {
	t.Helper()
	s := Open(filepath.Join(t.TempDir(), "primary.db"))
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
	seq := erru.Must(s.q.GetGlobalSeq(ctx))
	refused := errors.New("refused by validation")
	err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		if _, err := memberNodeMutation(ctx, q, u, "second"); err != nil {
			return err
		}
		return refused
	})
	if !errors.Is(err, refused) {
		t.Fatalf("commit = %v", err)
	}
	if *fatal != nil {
		t.Fatalf("a mutate that refused before q.Apply stopped the process: %v", *fatal)
	}
	if s.Projection().Tree().Root() != before || erru.Must(s.q.GetGlobalSeq(ctx)) != seq {
		t.Fatal("a refused write changed the tree or the sequence")
	}
	if err := s.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestCallerCancellationEndsAtTheFirstApply(t *testing.T) {
	s, fatal := openForContract(t)
	testNode(s, "member")
	before := s.Projection().Tree().Root()

	cancelled, cancel := context.WithCancel(context.Background())
	cancel()
	ran := false
	err := s.Commit(cancelled, nil, func(q *pq.Queries, u *WriteUpdate) error {
		ran = true
		return nil
	})
	if !errors.Is(err, context.Canceled) || ran {
		t.Fatalf("a commit for a caller that had gone ran=%v err=%v", ran, err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	err = s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		m, err := memberNodeMutation(ctx, q, u, "gone-before-apply")
		if err != nil {
			return err
		}
		cancel()
		return q.Apply(ctx, u, m)
	})
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("the first q.Apply for a caller that had gone = %v", err)
	}
	if *fatal != nil || s.Projection().Tree().Root() != before {
		t.Fatalf("a cancelled write edited the tree or stopped the process: %v", *fatal)
	}

	ctx, cancel = context.WithCancel(context.Background())
	defer cancel()
	err = s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		first, err := memberNodeMutation(ctx, q, u, "applied-one")
		if err != nil {
			return err
		}
		if err := q.Apply(ctx, u, first); err != nil {
			return err
		}
		cancel()
		second, err := memberNodeMutation(ctx, q, u, "applied-two")
		if err != nil {
			return err
		}
		return q.Apply(ctx, u, second)
	})
	if err != nil || *fatal != nil {
		t.Fatalf("a caller that went away after the first q.Apply failed the commit: %v, fatal %v", err, *fatal)
	}
	if s.Projection().Tree().Root() == before {
		t.Fatal("the commit did not edit the tree")
	}
	if err := s.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestTriggerErrorStopsTheProcess(t *testing.T) {
	s, fatal := openForContract(t)
	ctx := context.Background()
	broken := errors.New("trigger failed")
	s.RegisterUpdateTrigger(func(context.Context, *pq.Queries, *WriteUpdate) error { return broken })
	err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		m, err := memberNodeMutation(ctx, q, u, "member")
		if err != nil {
			return err
		}
		return q.Apply(ctx, u, m)
	})
	if !errors.Is(err, broken) || !errors.Is(*fatal, broken) {
		t.Fatalf("commit = %v, fatal = %v", err, *fatal)
	}
}

// A mutate that returns an error after q.Apply breaks the contract. Nothing
// in Commit detects it; CheckProjection is how a test does.
func TestCheckProjectionDetectsAnErrorAfterApply(t *testing.T) {
	s, _ := openForContract(t)
	ctx := context.Background()
	late := errors.New("validation after the write")
	err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		m, err := memberNodeMutation(ctx, q, u, "member")
		if err != nil {
			return err
		}
		if err := q.Apply(ctx, u, m); err != nil {
			return err
		}
		return late
	})
	if !errors.Is(err, late) {
		t.Fatalf("commit = %v", err)
	}
	if err := s.CheckProjection(ctx); err == nil {
		t.Fatal("the tree kept an edit the tables rolled back, and the check did not report it")
	}
}
