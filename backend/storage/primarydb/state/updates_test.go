package state

import (
	"context"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func TestSubscriberOverflowClosesOnlyTheSlowSubscriber(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	node := testNode(s, "primary")
	_, slow, unsubscribeSlow := Subscribe(s, func() struct{} { return struct{}{} }, func(*Commit) (int, bool) { return 0, true })
	defer unsubscribeSlow()
	_, fast, unsubscribeFast := Subscribe(s, func() struct{} { return struct{}{} }, func(c *Commit) (*apigen.Block, bool) {
		return c.Block, c.Block.Has(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
	})
	defer unsubscribeFast()
	only := func(b *apigen.Block, id uint64, kind apigen.MutationKind) bool {
		mutations := mutationsOfBlock(b)
		return len(mutations) == 1 && mutations[0].EntityID() == id && mutations[0].Kind() == kind
	}
	receive := func(want string, check func(*apigen.Block) bool) {
		t.Helper()
		select {
		case got, ok := <-fast:
			if !ok || !check(got) {
				t.Fatalf("fast subscriber expected %s, received %+v (open=%v)", want, got, ok)
			}
		case <-time.After(3 * time.Second):
			t.Fatalf("fast subscriber did not receive %s", want)
		}
	}
	dep := mustCreateDeploymentForNode(s, apigen.Context{}, defaultSpaceID, "overflow", node.ID, envRefSpec(nil, nil))
	receive("create", func(b *apigen.Block) bool {
		return only(b, dep.Deployment.ID, apigen.MutationKind_MUTATION_KIND_CREATE)
	})
	s.Mu.Lock()
	for i := 0; i <= SubscriberBuffer; i++ {
		s.publishLocked(t.Context(), &apigen.Block{})
	}
	s.Mu.Unlock()
	drained := 0
	for range slow {
		drained++
	}
	if drained != SubscriberBuffer {
		t.Fatalf("slow subscriber drained %d before close, want %d", drained, SubscriberBuffer)
	}
	unsubscribeSlow()
	deleteDeployment(s, apigen.Context{}, dep.Deployment.ID)
	receive("delete", func(b *apigen.Block) bool {
		return only(b, dep.Deployment.ID, apigen.MutationKind_MUTATION_KIND_DELETE)
	})
}

func TestAFinalizingCommitKeepsTheInstanceAndTheVersionThatLeftTheViewState(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	ctx := context.Background()
	node := testNode(s, "primary")
	dep := mustCreateDeploymentForNode(s, apigen.Context{}, defaultSpaceID, "rollover", node.ID, envRefSpec(nil, nil))
	old := createInstanceForTest(s, dep.Deployment.ID, dep.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeRunnerStatus(t, s, old.ID, apigen.RunningStatus_RUNNING_STATUS_STOPPED)
	next := updateDeploymentSpec(s, apigen.Context{}, dep.Deployment.ID, nonEmptySpec())
	if next.Version() == dep.Version() {
		t.Fatal("spec update did not produce a new version")
	}
	var created uint64
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		current, err := q.GetInstance(ctx, old.ID)
		if err != nil {
			return err
		}
		cfg, err := q.GetDeploymentVersion(ctx, next.Deployment.ID, next.Version())
		if err != nil {
			return err
		}
		created, err = q.NextInstanceID(ctx)
		if err != nil {
			return err
		}
		finalized := current.Value
		finalized.State = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
		finalized.Ending = apigen.InstanceEnding_INSTANCE_ENDING_CONFIRMED
		inst := &apigen.Instance{ID: created, Deployment: apigen.DeploymentRef{DeploymentID: cfg.Deployment.ID, Version: cfg.Version()}, NodeID: node.ID, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING}
		b.Apply(ctx, pq.InstanceMutation(pq.Update, &finalized), pq.InstanceMutation(pq.Create, inst))
		return nil
	}))
	if kept, err := s.q.GetInstance(ctx, old.ID); err != nil || kept.Value.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		t.Fatalf("the finalized instance is not kept: %+v, %v", kept, err)
	}
	if _, err := s.q.GetDeploymentVersion(ctx, dep.Deployment.ID, dep.Version()); err != nil {
		t.Fatalf("the unpinned version is not kept: %v", err)
	}
	if view := erru.Must(s.q.ListNonFinalInstancesForDeployment(ctx, dep.Deployment.ID)); len(view) != 1 || view[0].InstanceID != created {
		t.Fatalf("the view state holds %+v, want the new instance alone", view)
	}
	if view := erru.Must(s.q.ListViewVersionsOf(ctx, dep.Deployment.ID)); len(view) != 1 || view[0].Version() != next.Version() {
		t.Fatalf("the view state holds the versions %+v, want the current one alone", view)
	}
}
