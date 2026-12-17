package reconciler

import (
	"context"
	"errors"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/metrics"
)

type noNodeMetrics struct{}

func (noNodeMetrics) ConsumeNode(context.Context, metrics.NodeSample) {}

// testHost is a host half over a profile of test files. It reads no facts
// of the machine.
func testHost(t *testing.T, runtime func(context.Context) error) (*Host, chan HostStatus) {
	t.Helper()
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	statuses := make(chan HostStatus, 8)
	h := &Host{
		ctx:        ctx,
		cfg:        HostConfig{Status: func(s HostStatus) { statuses <- s }, NodeMetrics: noNodeMetrics{}, Runtime: runtime},
		kick:       make(chan struct{}, 1),
		observeNow: make(chan struct{}, 1),
	}
	p, _, _ := testProfiles(t, "Include DIR/sshd_config.d/*.conf\n", includeSudoers)
	p.changed = h.report
	h.profiles = p
	go h.profiles.run(ctx, time.Hour)
	go h.runRuntime(ctx)
	return h, statuses
}

func nextHostStatus(t *testing.T, statuses chan HostStatus) HostStatus {
	t.Helper()
	select {
	case s := <-statuses:
		return s
	case <-time.After(5 * time.Second):
		t.Fatal("the host reported no status")
		panic("unreachable")
	}
}

var testPrefix = []byte{0xfd, 1, 2, 3, 4, 5}

func TestHostWithoutContainersInstallsNoRuntime(t *testing.T) {
	var installs atomic.Int32
	h, statuses := testHost(t, func(context.Context) error { installs.Add(1); return nil })
	h.Apply(HostDesired{NodeVersion: 3, Prefix: testPrefix})
	status := nextHostStatus(t, statuses)
	if status.NodeVersion != 3 || status.ContainersReady || len(status.Failures) != 0 {
		t.Fatalf("status = %+v, want version 3 with no containers and no failure", status)
	}
	h.Apply(HostDesired{NodeVersion: 4, Prefix: testPrefix})
	if status = nextHostStatus(t, statuses); status.NodeVersion != 4 {
		t.Fatalf("status = %+v, want version 4", status)
	}
	if installs.Load() != 0 {
		t.Fatal("a node without the containers capability installed the container runtime")
	}
}

func TestHostReportsTheRuntimeAndTriesAFailureAgain(t *testing.T) {
	old := runtimeRetry
	runtimeRetry = 10 * time.Millisecond
	t.Cleanup(func() { runtimeRetry = old })
	var installs atomic.Int32
	h, statuses := testHost(t, func(context.Context) error {
		if installs.Add(1) == 1 {
			return errors.New("no network")
		}
		return nil
	})
	h.Apply(HostDesired{NodeVersion: 2, Prefix: testPrefix, Containers: true})
	failed := nextHostStatus(t, statuses)
	if failed.ContainersReady || len(failed.Failures) != 1 || failed.Failures[0].Part != apigen.ReconcilePart_RECONCILE_PART_DEPENDENCIES {
		t.Fatalf("status = %+v, want a failure of the dependencies", failed)
	}
	ready := nextHostStatus(t, statuses)
	if ready.NodeVersion != 2 || !ready.ContainersReady || len(ready.Failures) != 0 {
		t.Fatalf("status = %+v, want version 2 ready for containers", ready)
	}
}
