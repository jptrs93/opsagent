package runner

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"testing"
	"testing/synctest"
	"time"

	containerd "github.com/containerd/containerd/v2/client"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/ctrd"
)

// fakeTask is the containerd task of a container a previous agent process
// left running. It ends on endsOn, and on SIGKILL always. Like the daemon, it
// refuses to be deleted while it runs.
type fakeTask struct {
	containerd.Task
	endsOn syscall.Signal

	mu      sync.Mutex
	signals []syscall.Signal
	ended   chan struct{}
	deleted bool
}

func newFakeTask(endsOn syscall.Signal) *fakeTask {
	return &fakeTask{endsOn: endsOn, ended: make(chan struct{})}
}

func (f *fakeTask) Pid() uint32 { return 0 }

func (f *fakeTask) Kill(_ context.Context, sig syscall.Signal, _ ...containerd.KillOpts) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.signals = append(f.signals, sig)
	if (sig == f.endsOn || sig == syscall.SIGKILL) && !f.hasEndedLocked() {
		close(f.ended)
	}
	return nil
}

func (f *fakeTask) Wait(context.Context) (<-chan containerd.ExitStatus, error) {
	ch := make(chan containerd.ExitStatus, 1)
	go func() {
		<-f.ended
		ch <- *containerd.NewExitStatus(143, time.Now(), nil)
	}()
	return ch, nil
}

func (f *fakeTask) Status(context.Context) (containerd.Status, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.hasEndedLocked() {
		return containerd.Status{Status: containerd.Stopped, ExitStatus: 143}, nil
	}
	return containerd.Status{Status: containerd.Running}, nil
}

func (f *fakeTask) Delete(context.Context, ...containerd.ProcessDeleteOpts) (*containerd.ExitStatus, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	if !f.hasEndedLocked() {
		return nil, errors.New("task must be stopped before deletion")
	}
	f.deleted = true
	return containerd.NewExitStatus(143, time.Now(), nil), nil
}

func (f *fakeTask) hasEndedLocked() bool {
	select {
	case <-f.ended:
		return true
	default:
		return false
	}
}

// state is the signals the task has been sent and whether it has been deleted.
func (f *fakeTask) state() ([]syscall.Signal, bool) {
	f.mu.Lock()
	defer f.mu.Unlock()
	return slices.Clone(f.signals), f.deleted
}

// fakeContainer is one container in the fake daemon: the listing of its
// deployment and its task.
type fakeContainer struct {
	id   string
	task *fakeTask

	// listing is closed when the first listing has reached the daemon, and a
	// listing does not answer before release is closed.
	listing     chan struct{}
	listingOnce sync.Once
	release     chan struct{}
	// failures is how many listings fail before one answers.
	failures  atomic.Int32
	listings  atomic.Int32
	cancelled atomic.Bool
}

func newFakeContainer(deploymentID, instanceID uint64, endsOn syscall.Signal) *fakeContainer {
	return &fakeContainer{
		id:      containerID(containerFamily(deploymentID, 3, instanceID), 1),
		task:    newFakeTask(endsOn),
		listing: make(chan struct{}),
		release: make(chan struct{}),
	}
}

func (c *fakeContainer) list(ctx context.Context) ([]string, error) {
	c.listings.Add(1)
	c.listingOnce.Do(func() { close(c.listing) })
	select {
	case <-c.release:
	case <-ctx.Done():
		c.cancelled.Store(true)
		return nil, ctx.Err()
	}
	if c.failures.Add(-1) >= 0 {
		return nil, errors.New("containerd is not answering")
	}
	if _, deleted := c.task.state(); deleted {
		return nil, nil
	}
	return []string{c.id}, nil
}

// fakeContainerd stands in for the daemon in what a reattach asks of it.
func fakeContainerd(t *testing.T, containers ...*fakeContainer) {
	t.Helper()
	prevList, prevLoad := listContainerIDs, loadTask
	t.Cleanup(func() { listContainerIDs, loadTask = prevList, prevLoad })
	listContainerIDs = func(ctx context.Context, prefix string) ([]string, error) {
		for _, c := range containers {
			if strings.HasPrefix(c.id, prefix) {
				return c.list(ctx)
			}
		}
		return nil, nil
	}
	loadTask = func(_ context.Context, id string) (*ctrd.Task, error) {
		for _, c := range containers {
			if st, _ := c.task.Status(context.Background()); c.id == id && st.Status == containerd.Running {
				return ctrd.NewTask(c.task), nil
			}
		}
		return nil, ctrd.ErrNotFound
	}
}

// stoppedObservingStore records what had been done to the task at the moment
// STOPPED was published.
type stoppedObservingStore struct {
	fakeOperatorStore
	task *fakeTask

	obsMu            sync.Mutex
	stoppedPublished bool
	signalsAtStopped []syscall.Signal
	deletedAtStopped bool
}

func (s *stoppedObservingStore) MustWriteInstanceStatus(instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	s.fakeOperatorStore.MustWriteInstanceStatus(instanceID, f)
	statuses := s.runnerStatuses()
	if len(statuses) == 0 || statuses[len(statuses)-1].Status != apigen.RunningStatus_RUNNING_STATUS_STOPPED {
		return
	}
	s.obsMu.Lock()
	defer s.obsMu.Unlock()
	if !s.stoppedPublished {
		s.stoppedPublished = true
		s.signalsAtStopped, s.deletedAtStopped = s.task.state()
	}
}

func (s *stoppedObservingStore) atStopped() (published bool, signals []syscall.Signal, deleted bool) {
	s.obsMu.Lock()
	defer s.obsMu.Unlock()
	return s.stoppedPublished, s.signalsAtStopped, s.deletedAtStopped
}

// reattachTestRunner builds a runner reattached to the container, as the
// operator does at agent start, without starting its run loop. The deployment
// uses the host network, so the test reaches no network state of the machine;
// the ids are far from any a real node holds.
func reattachTestRunner(deploymentID, instanceID uint64, mode containerStartupMode, store *stoppedObservingStore) *containerRunner {
	dep := containerDeployment(deploymentID, 3, apigen.ContainerRuntime{DefaultVolume: apigen.DefaultVolumeMount{Disabled: true}})
	dep.Deployment.Spec.Networking = apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST}
	prev := apigen.RunnerStatus{RunningArtifact: "example/app:v3", Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING}
	return buildReAttachedContainerRunner(store, nil, instanceID, 1, dep, prev, mode)
}

func assertStoppedOnlyAfterTheContainerWas(t *testing.T, store *stoppedObservingStore, want []syscall.Signal) {
	t.Helper()
	signals, deleted := store.task.state()
	if !slices.Equal(signals, want) {
		t.Fatalf("signals sent to the adopted container = %v, want %v", signals, want)
	}
	if !deleted {
		t.Fatal("the adopted container was not deleted")
	}
	published, signalsAtStopped, deletedAtStopped := store.atStopped()
	if !published {
		t.Fatalf("statuses = %+v, want STOPPED published", store.runnerStatuses())
	}
	if !slices.Equal(signalsAtStopped, want) || !deletedAtStopped {
		t.Fatalf("STOPPED was published with signals=%v deleted=%v, want it only after %v and the delete", signalsAtStopped, deletedAtStopped, want)
	}
	statuses := store.runnerStatuses()
	if last := statuses[len(statuses)-1]; last.Status != apigen.RunningStatus_RUNNING_STATUS_STOPPED {
		t.Fatalf("last status = %v, want STOPPED", last.Status)
	}
}

// A Stop that arrives while the runner is still finding the container a
// previous agent process left must stop that container. The runner held no
// task yet, so Stop had nothing to signal and cancelled the lookup, and the
// cancelled lookup was read as a placement with no container: STOPPED was
// published over a container that kept running.
func TestStopDuringAdoptionStopsTheAdoptedContainer(t *testing.T) {
	modes := []struct {
		name string
		mode containerStartupMode
	}{
		{"reattach running", containerStartupReattachRunning},
		{"reattach stopped", containerStartupReattachStopped},
	}
	workloads := []struct {
		name   string
		endsOn syscall.Signal
		want   []syscall.Signal
	}{
		{"exits on SIGTERM", syscall.SIGTERM, []syscall.Signal{syscall.SIGTERM}},
		// Takes the 3 seconds of grace before SIGKILL.
		{"ignores SIGTERM", syscall.SIGKILL, []syscall.Signal{syscall.SIGTERM, syscall.SIGKILL}},
	}

	type testCase struct {
		name       string
		mode       containerStartupMode
		want       []syscall.Signal
		slow       bool
		deployment uint64
		container  *fakeContainer
	}
	var cases []testCase
	var containers []*fakeContainer
	for _, m := range modes {
		for _, w := range workloads {
			deployment := uint64(3_900_000_001 + len(cases))
			c := newFakeContainer(deployment, testInstanceID, w.endsOn)
			containers = append(containers, c)
			cases = append(cases, testCase{
				name:       fmt.Sprintf("%s, container %s", m.name, w.name),
				mode:       m.mode,
				want:       w.want,
				slow:       w.endsOn != syscall.SIGTERM,
				deployment: deployment,
				container:  c,
			})
		}
	}
	fakeContainerd(t, containers...)

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if tc.slow && testing.Short() {
				t.Skip("waits the grace period of a stop")
			}
			t.Parallel()
			store := &stoppedObservingStore{task: tc.container.task}
			r := reattachTestRunner(tc.deployment, testInstanceID, tc.mode, store)
			go r.run()

			// The adoption is in its listing, and stays there until released.
			<-tc.container.listing
			stopped := make(chan struct{})
			go func() {
				r.Stop()
				close(stopped)
			}()
			for !r.stopping.Load() {
				time.Sleep(time.Millisecond)
			}
			// Time for a Stop that does not wait for the adoption to cancel it.
			time.Sleep(20 * time.Millisecond)
			close(tc.container.release)

			select {
			case <-stopped:
			case <-time.After(20 * time.Second):
				t.Fatal("Stop did not return")
			}
			assertStoppedOnlyAfterTheContainerWas(t, store, tc.want)
			if tc.container.cancelled.Load() {
				t.Fatal("Stop cancelled the listing of the adoption")
			}
		})
	}
}

// A listing that fails says nothing about whether the placement has a
// container. Taken for an empty listing, it published STOPPED (or started
// another run) beside a container that was still running.
func TestAdoptionAsksAgainWhenTheListingFails(t *testing.T) {
	prevInterval := adoptionRetryInterval
	adoptionRetryInterval = time.Millisecond
	t.Cleanup(func() { adoptionRetryInterval = prevInterval })

	const failures = 3
	newContainer := func(deployment uint64) *fakeContainer {
		c := newFakeContainer(deployment, testInstanceID, syscall.SIGTERM)
		c.failures.Store(failures)
		close(c.release)
		return c
	}

	t.Run("reattach stopped", func(t *testing.T) {
		const deployment = 3_900_000_011
		c := newContainer(deployment)
		fakeContainerd(t, c)
		store := &stoppedObservingStore{task: c.task}
		r := reattachTestRunner(deployment, testInstanceID, containerStartupReattachStopped, store)
		go r.run()
		r.Stop()

		if got := c.listings.Load(); got <= failures {
			t.Fatalf("listings = %d, want the listing asked again after %d failures", got, failures)
		}
		assertStoppedOnlyAfterTheContainerWas(t, store, []syscall.Signal{syscall.SIGTERM})
		if statuses := store.runnerStatuses(); len(statuses) != 1 {
			t.Fatalf("statuses = %+v, want STOPPED alone", statuses)
		}
	})

	t.Run("reattach running", func(t *testing.T) {
		const deployment = 3_900_000_012
		c := newContainer(deployment)
		fakeContainerd(t, c)
		store := &stoppedObservingStore{task: c.task}
		r := reattachTestRunner(deployment, testInstanceID, containerStartupReattachRunning, store)
		go r.run()

		select {
		case <-r.adopted:
		case <-time.After(5 * time.Second):
			t.Fatal("the runner did not settle its adoption")
		}
		if r.getTask() == nil {
			t.Fatal("the runner did not adopt the container once the listing answered")
		}
		if signals, deleted := c.task.state(); len(signals) != 0 || deleted {
			t.Fatalf("the adopted container was sent %v, deleted=%v; want it left running", signals, deleted)
		}
		r.Stop()
		assertStoppedOnlyAfterTheContainerWas(t, store, []syscall.Signal{syscall.SIGTERM})
		for _, st := range store.runnerStatuses() {
			if st.Status == apigen.RunningStatus_RUNNING_STATUS_CRASHED {
				t.Fatalf("statuses = %+v, want no CRASHED: the container never stopped running", store.runnerStatuses())
			}
		}
	})
}

func TestStopWaitsForTaskLookupToRecover(t *testing.T) {
	for _, mode := range []containerStartupMode{containerStartupReattachRunning, containerStartupReattachStopped} {
		synctest.Test(t, func(t *testing.T) {
			const deployment = 3_900_000_013
			c := newFakeContainer(deployment, testInstanceID, syscall.SIGTERM)
			close(c.release)
			fakeContainerd(t, c)
			store := &stoppedObservingStore{task: c.task}
			r := reattachTestRunner(deployment, testInstanceID, mode, store)

			load := loadTask
			var attempts atomic.Int32
			loadTask = func(ctx context.Context, id string) (*ctrd.Task, error) {
				switch attempts.Add(1) {
				case 1:
					<-ctx.Done()
					return nil, ctx.Err()
				case 2:
					return nil, errors.New("containerd unavailable")
				default:
					return load(ctx, id)
				}
			}
			go r.run()
			synctest.Wait()
			stopped := make(chan struct{})
			go func() {
				r.Stop()
				close(stopped)
			}()
			time.Sleep(adoptionTimeout + adoptionRetryInterval)
			synctest.Wait()
			if n := attempts.Load(); n != 2 || len(store.runnerStatuses()) != 0 {
				t.Fatalf("after timeout and retry: attempts=%d statuses=%v, want two attempts and no writes", n, store.runnerStatuses())
			}
			select {
			case <-stopped:
			case <-time.After(2 * adoptionRetryInterval):
				t.Fatal("runner did not stop after task lookup recovered")
			}
			assertStoppedOnlyAfterTheContainerWas(t, store, []syscall.Signal{syscall.SIGTERM})
		})
	}
}

func TestAdoptionAfterTaskDisappears(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		const deployment = 3_900_000_014
		c := newFakeContainer(deployment, testInstanceID, syscall.SIGTERM)
		close(c.release)
		fakeContainerd(t, c)
		store := &stoppedObservingStore{task: c.task}
		r := reattachTestRunner(deployment, testInstanceID, containerStartupReattachStopped, store)
		attempts := 0
		loadTask = func(context.Context, string) (*ctrd.Task, error) {
			attempts++
			if attempts == 1 {
				return nil, context.DeadlineExceeded
			}
			return nil, fmt.Errorf("task disappeared: %w", ctrd.ErrNotFound)
		}
		go r.run()
		select {
		case <-r.done:
		case <-time.After(2 * adoptionRetryInterval):
			t.Fatal("adoption kept retrying after confirmed absence")
		}
		statuses := store.runnerStatuses()
		if attempts != 2 || len(statuses) != 1 || statuses[0].Status != apigen.RunningStatus_RUNNING_STATUS_STOPPED || statuses[0].NumberOfRestarts != 1 {
			t.Fatalf("attempts=%d statuses=%v, want two attempts and STOPPED with run 1 accounted for", attempts, statuses)
		}
	})
}
