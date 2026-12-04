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

func TestScheduledSubscriberDeliversCommittedStates(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	node := testNode(s, "primary")
	dep := mustCreateDeploymentForNode(s, apigen.Context{}, defaultSpaceID, "instances", node.ID, envRefSpec(nil, nil))
	inst := createInstanceForTest(s, dep.Deployment.ID, dep.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	initial, updates, unsubscribe := s.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer unsubscribe()
	if len(initial) != 1 || initial[0].Instance.ID != inst.ID {
		t.Fatalf("initial snapshot = %+v", initial)
	}
	setInstanceState(s, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	select {
	case got, ok := <-updates:
		if !ok || len(got) != 1 || got[0].Instance.ID != inst.ID || got[0].Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			t.Fatalf("post-commit update = %+v (open=%v)", got, ok)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("subscriber did not receive the committed state")
	}
	unsubscribe()
	if _, ok := <-updates; ok {
		t.Fatal("unsubscribe did not close the channel")
	}
	if after := s.FetchScheduledSnapshot(nil); len(after) != 0 {
		t.Fatalf("snapshot still lists the finalized instance: %+v", after)
	}
}

func TestScheduledSubscriberDeliversAnInstanceThatLeftTheViewStateInItsFinalizingCommit(t *testing.T) {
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
	_, updates, unsubscribe := s.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer unsubscribe()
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
	if view := erru.Must(s.q.ListViewInstancesOf(ctx, dep.Deployment.ID)); len(view) != 1 || view[0].InstanceID != created {
		t.Fatalf("the view state holds %+v, want the new instance alone", view)
	}
	if view := erru.Must(s.q.ListViewVersionsOf(ctx, dep.Deployment.ID)); len(view) != 1 || view[0].Version() != next.Version() {
		t.Fatalf("the view state holds the versions %+v, want the current one alone", view)
	}
	select {
	case got, ok := <-updates:
		if !ok || len(got) != 2 {
			t.Fatalf("post-commit update = %+v (open=%v), want the finalized and the new instance", got, ok)
		}
		byID := map[uint64]apigen.InstanceState{}
		for _, st := range got {
			byID[st.Instance.ID] = st
		}
		gone, ok := byID[old.ID]
		if !ok || gone.Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			t.Fatalf("instance %d, which left the view state, not delivered as finalized: %+v", old.ID, got)
		}
		if gone.Config.Deployment.ID != dep.Deployment.ID || gone.Config.Version() != dep.Version() || gone.Config.Deployment.Name != "rollover" {
			t.Fatalf("config of the instance that left the view state = %+v, want version %d of deployment %d", gone.Config, dep.Version(), dep.Deployment.ID)
		}
		if !gone.Status.Present || gone.Status.Value.Runner.Value.Status != apigen.RunningStatus_RUNNING_STATUS_STOPPED {
			t.Fatalf("status of the instance that left the view state = %+v, want the STOPPED it ended on", gone.Status)
		}
		fresh, ok := byID[created]
		if !ok || fresh.Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING || fresh.Config.Version() != next.Version() {
			t.Fatalf("new instance %d = %+v", created, fresh)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("subscriber did not receive the finalizing commit")
	}
}
