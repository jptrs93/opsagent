package reconciler

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/metrics"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodecapacity"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/runtimebin"
)

type noNodeMetrics struct{}

func (noNodeMetrics) ConsumeNode(context.Context, metrics.NodeSample) {}

// testHost is a host half over a profile of test files. It reads no facts
// of the machine.
func testHost(t *testing.T, runtime func(context.Context) error) (*Host, chan HostStatus) {
	t.Helper()
	h, statuses := testHostBeforeNvidia(t, runtime)
	h.readNvidia(h.ctx, nvidiaOf(t, "", ""))
	return h, statuses
}

// nvidiaOf is a machine with the driver and the toolkit of the versions,
// and without the one whose version is empty.
func nvidiaOf(t *testing.T, driver, toolkit string) nodecapacity.Reader {
	t.Helper()
	sys := t.TempDir()
	if driver != "" {
		path := filepath.Join(sys, "module/nvidia/version")
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(driver+"\n"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	return nodecapacity.Reader{Sys: sys, Ctk: func(context.Context, ...string) ([]byte, error) {
		if toolkit == "" {
			return nil, errors.New("nvidia-ctk: not found")
		}
		return []byte("NVIDIA Container Toolkit CLI version " + toolkit + "\ncommit: 9b69590c7428470a72f2ae05f826412976af1395\n"), nil
	}}
}

func testHostBeforeNvidia(t *testing.T, runtime func(context.Context) error) (*Host, chan HostStatus) {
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
	if status.NodeVersion != 3 || status.ContainersReady || status.Failures != (apigen.ReconcileFailures{}) {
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
	if failed.ContainersReady || failed.Failures != (apigen.ReconcileFailures{Dependencies: uint32(runtimebin.Unknown)}) {
		t.Fatalf("status = %+v, want a failure of the dependencies", failed)
	}
	ready := nextHostStatus(t, statuses)
	if ready.NodeVersion != 2 || !ready.ContainersReady || ready.Failures != (apigen.ReconcileFailures{}) {
		t.Fatalf("status = %+v, want version 2 ready for containers", ready)
	}
}

func TestAFailureOfTheRuntimeStatesItsCause(t *testing.T) {
	old := runtimeRetry
	runtimeRetry = time.Hour
	t.Cleanup(func() { runtimeRetry = old })
	for _, tc := range []struct {
		name string
		err  error
		want runtimebin.Cause
	}{
		{"a download", runtimebin.Failed(runtimebin.DownloadFailed, errors.New("GET https://example.test/runc.amd64: 503 Service Unavailable")), runtimebin.DownloadFailed},
		{"a start", fmt.Errorf("provisioning: %w", runtimebin.Failed(runtimebin.StartFailed, errors.New("exit status 1"))), runtimebin.StartFailed},
		{"no cause", errors.New("unsupported architecture riscv64 (need amd64 or arm64)"), runtimebin.Unknown},
	} {
		t.Run(tc.name, func(t *testing.T) {
			h, statuses := testHost(t, func(context.Context) error { return tc.err })
			h.Apply(HostDesired{NodeVersion: 2, Prefix: testPrefix, Containers: true})
			failed := nextHostStatus(t, statuses)
			if failed.ContainersReady || failed.Failures != (apigen.ReconcileFailures{Dependencies: uint32(tc.want)}) {
				t.Fatalf("status = %+v, want the failure %d of the dependencies alone", failed, tc.want)
			}
		})
	}
}

func TestAStatusCrossesThePipeAsTheWorkerReadsIt(t *testing.T) {
	host := HostStatus{
		NodeVersion:     3,
		MissingAccounts: []string{"ann"},
		Failures:        apigen.ReconcileFailures{ProfileSsh: uint32(profileOverridden), Dependencies: uint32(runtimebin.StartFailed)},
		RuntimeVersions: apigen.RuntimeVersions{Containerd: "2.3.7", Runc: "1.5.3"},
		ContainersReady: true,
	}
	raw, err := json.Marshal(host)
	want := `{"node_version":3,"missing_accounts":["ann"],"failures":{"profile_ssh":6,"dependencies":5},"runtime_versions":{"containerd":"2.3.7","runc":"1.5.3"},"containers_ready":true}`
	if err != nil || string(raw) != want {
		t.Fatalf("the status of the host is sent as %s (%v), want %s", raw, err, want)
	}
	raw, err = json.Marshal(HostStatus{NodeVersion: 3})
	want = `{"node_version":3,"missing_accounts":null,"failures":{},"runtime_versions":{},"containers_ready":false}`
	if err != nil || string(raw) != want {
		t.Fatalf("a status of no failure and no runtime is sent as %s (%v), want %s", raw, err, want)
	}
	node := apigen.NodeReportedStatus{NodeVersion: 3, Failures: apigen.ReconcileFailures{Proxy: uint32(proxyCrashed)}}
	raw, err = json.Marshal(node)
	want = `{"node_id":0,"node_version":3,"failures":{"proxy":7}}`
	if err != nil || string(raw) != want {
		t.Fatalf("the status of the containers is sent as %s (%v), want %s", raw, err, want)
	}
	if settled := (apigen.NodeReportedStatus{NodeVersion: 3}); bytes.Equal(node.Encode(), settled.Encode()) {
		t.Fatal("a status with a failure encodes as the status without it")
	}
}

func TestHostStatesTheNvidiaSoftwareOnceItIsReadAndAgainWhenItChanges(t *testing.T) {
	h, statuses := testHostBeforeNvidia(t, func(context.Context) error { return nil })
	h.Apply(HostDesired{NodeVersion: 3, Prefix: testPrefix})
	select {
	case s := <-statuses:
		t.Fatalf("the host reported %+v before it read the NVIDIA software", s)
	case <-time.After(200 * time.Millisecond):
	}
	h.readNvidia(h.ctx, nvidiaOf(t, "570.86.16", "1.17.4"))
	status := nextHostStatus(t, statuses)
	if status.NodeVersion != 3 || status.NvidiaDriverVersion != "570.86.16" || status.NvidiaContainerToolkitVersion != "1.17.4" {
		t.Fatalf("status = %+v, want version 3 with the driver 570.86.16 and the toolkit 1.17.4", status)
	}
	raw, err := json.Marshal(status)
	if err != nil || !strings.Contains(string(raw), `"nvidia_driver_version":"570.86.16"`) || !strings.Contains(string(raw), `"nvidia_container_toolkit_version":"1.17.4"`) {
		t.Fatalf("the status is sent as %s (%v)", raw, err)
	}
	h.readNvidia(h.ctx, nvidiaOf(t, "570.86.16", "1.17.4"))
	h.readNvidia(h.ctx, nvidiaOf(t, "570.133.07", "1.17.4"))
	if status = nextHostStatus(t, statuses); status.NvidiaDriverVersion != "570.133.07" || status.NvidiaContainerToolkitVersion != "1.17.4" {
		t.Fatalf("status = %+v, want one status with the driver 570.133.07", status)
	}
	h.readNvidia(h.ctx, nvidiaOf(t, "", ""))
	status = nextHostStatus(t, statuses)
	raw, err = json.Marshal(status)
	if err != nil || status.NvidiaDriverVersion != "" || strings.Contains(string(raw), "nvidia") {
		t.Fatalf("a machine without the driver and the toolkit is sent as %s (%v)", raw, err)
	}
}
