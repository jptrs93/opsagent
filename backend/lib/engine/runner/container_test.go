package runner

import (
	"context"
	"errors"
	"net"
	"os"
	"path/filepath"
	"reflect"
	"syscall"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage"
)

func TestComputeContainerBackoff(t *testing.T) {
	tests := []struct {
		crashCount int
		want       time.Duration
	}{
		{crashCount: 0, want: time.Second},
		{crashCount: 1, want: time.Second},
		{crashCount: 2, want: 2 * time.Second},
		{crashCount: 7, want: 64 * time.Second},
		{crashCount: 12, want: 2048 * time.Second},
		{crashCount: 13, want: time.Hour},
		{crashCount: 100, want: time.Hour},
	}

	for _, tt := range tests {
		if got := computeContainerBackoff(tt.crashCount); got != tt.want {
			t.Errorf("computeContainerBackoff(%d) = %s, want %s", tt.crashCount, got, tt.want)
		}
	}
}

func TestContainerRunnerShouldPublishStopped(t *testing.T) {
	tests := []struct {
		name string
		st   apigen.RunnerStatus
		want bool
	}{
		{
			name: "already stopped",
			st: apigen.RunnerStatus{
				Status: apigen.RunningStatus_RUNNING_STATUS_STOPPED,
			},
			want: false,
		},
		{
			name: "stopped stale pid",
			st: apigen.RunnerStatus{
				Status:     apigen.RunningStatus_RUNNING_STATUS_STOPPED,
				RunningPid: apigen.Some[uint32](123),
			},
			want: true,
		},
		{
			name: "no deployment",
			st: apigen.RunnerStatus{
				Status: apigen.RunningStatus_RUNNING_STATUS_NO_DEPLOYMENT,
			},
			want: false,
		},
		{
			name: "running",
			st: apigen.RunnerStatus{
				Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING,
			},
			want: true,
		},
		{
			name: "crashed",
			st: apigen.RunnerStatus{
				Status: apigen.RunningStatus_RUNNING_STATUS_CRASHED,
			},
			want: true,
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			r := &containerRunner{status: tt.st}
			if got := r.shouldPublishStopped(); got != tt.want {
				t.Fatalf("shouldPublishStopped() = %v, want %v", got, tt.want)
			}
		})
	}
}

func TestCountEnvVars(t *testing.T) {
	plain := "value"
	got := countEnvVars(map[string]apigen.EnvVar{
		"PLAIN":  literalEnv(plain),
		"SECRET": secretEnv(1, 1),
		"CONFIG": plainValueEnv(2, 1),
		"ASSET":  assetEnv("bundle", 3, 1),
		"EMPTY":  {},
	})

	if got.plain != 1 || got.secret != 1 || got.config != 1 || got.asset != 1 {
		t.Fatalf("countEnvVars() = %+v, want one of each", got)
	}
}

func TestFormatMountPaths(t *testing.T) {
	got := formatMountPaths([]ctrd.Mount{
		{Source: "/host/var", Dest: "/var"},
		{Source: "/host/config", Dest: "/etc/config", ReadOnly: true},
	})
	want := "/host/var->/var(rw);/host/config->/etc/config(ro)"
	if got != want {
		t.Fatalf("formatMountPaths() = %q, want %q", got, want)
	}
}

func TestDefaultVolumeDest(t *testing.T) {
	tests := []struct {
		name     string
		user     string
		override string
		want     string
	}{
		{name: "root", user: "", want: "/data"},
		{name: "named user", user: "app", want: "/data"},
		{name: "numeric user", user: "1000:1000", want: "/data"},
		{name: "override", user: "app", override: "/srv/data", want: "/srv/data"},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if got := defaultVolumeDest(tt.override); got != tt.want {
				t.Fatalf("defaultVolumeDest(%q) = %q, want %q", tt.override, got, tt.want)
			}
		})
	}
}

func TestContainerMountsUsesExecutableAssetCachePath(t *testing.T) {
	dep := containerDeployment(7, 1, apigen.ContainerRuntime{DefaultVolume: apigen.DefaultVolumeMount{Disabled: true}, AssetMounts: []apigen.AssetMount{{Asset: apigen.AssetRef{AssetID: 8, Version: 1}, ContainerPath: "/etc/app.conf", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY}, {Asset: apigen.AssetRef{AssetID: 9, Version: 2}, ContainerPath: "/docker-entrypoint-initdb.d/init.sh", Permission: apigen.FilePermission_FILE_PERMISSION_READ_EXECUTE}}})

	mounts, dataHost, _ := containerMounts(dep)
	if dataHost != "" {
		t.Fatalf("dataHost = %q, want empty", dataHost)
	}
	if len(mounts) != 2 {
		t.Fatalf("mounts len = %d, want 2", len(mounts))
	}
	if mounts[0].Source != runtimeinputs.AssetCachePathWithMode(apigen.ValueRef{ID: 8, Version: 1}, false) || !mounts[0].ReadOnly {
		t.Fatalf("readonly asset mount = %+v", mounts[0])
	}
	if mounts[1].Source != runtimeinputs.AssetCachePathWithMode(apigen.ValueRef{ID: 9, Version: 2}, true) || !mounts[1].ReadOnly {
		t.Fatalf("executable asset mount = %+v", mounts[1])
	}
}

func TestBuildContainerRunnerUsesResourceOverrides(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	dep := containerDeployment(7, 3, apigen.ContainerRuntime{DefaultVolume: apigen.DefaultVolumeMount{Disabled: true}, DevShmSizeKb: apigen.Some[uint32](65536), FileDescriptorLimit: apigen.Some[uint32](4096)})
	dep.Deployment.SpaceID = 5
	r := buildContainerRunner(ctx, cancel, &fakeOperatorStore{}, nil, opendeployTestInstanceID, 1, dep)
	if r.devShmSizeKB != 65536 {
		t.Fatalf("devShmSizeKB = %d, want 65536", r.devShmSizeKB)
	}
	if r.fileDescLimit != 4096 {
		t.Fatalf("fileDescLimit = %d, want 4096", r.fileDescLimit)
	}
	if r.spaceID != 5 {
		t.Fatalf("spaceID = %d, want 5", r.spaceID)
	}
	if r.deploymentVersion != 3 {
		t.Fatalf("deploymentVersion = %d, want 3", r.deploymentVersion)
	}
}

func TestContainerMountsTranslatesMountsAndPermissions(t *testing.T) {
	oldVolumesDir := ainit.StaticConfig.VolumesDir
	ainit.StaticConfig.VolumesDir = "/var/lib/opendeploy-volumes"
	t.Cleanup(func() { ainit.StaticConfig.VolumesDir = oldVolumesDir })

	dep := containerDeployment(7, 1, apigen.ContainerRuntime{DefaultVolume: apigen.DefaultVolumeMount{ContainerPath: "/state"}, CrossDeploymentMounts: []apigen.CrossDeploymentMount{{DeploymentID: 12, ContainerPath: "/shared-ro", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY}, {DeploymentID: 13, ContainerPath: "/shared-rw", Permission: apigen.FilePermission_FILE_PERMISSION_READ_WRITE}}, Mounts: []apigen.HostMount{{HostPath: "/host/config", ContainerPath: "/config", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY}}})

	mounts, dataHost, _ := containerMounts(dep)
	if dataHost != "/var/lib/opendeploy-volumes/7/default" {
		t.Fatalf("dataHost = %q", dataHost)
	}
	want := []ctrd.Mount{
		{Source: "/var/lib/opendeploy-volumes/7/default", Dest: "/state"},
		{Source: "/var/lib/opendeploy-volumes/12/default", Dest: "/shared-ro", ReadOnly: true},
		{Source: "/var/lib/opendeploy-volumes/13/default", Dest: "/shared-rw"},
		{Source: "/host/config", Dest: "/config", ReadOnly: true},
	}
	if !reflect.DeepEqual(mounts, want) {
		t.Fatalf("mounts = %#v; want %#v", mounts, want)
	}
}

func TestContainerMountsUseTheResolvedVolume(t *testing.T) {
	oldVolumesDir := ainit.StaticConfig.VolumesDir
	ainit.StaticConfig.VolumesDir = "/var/lib/opendeploy-volumes"
	oldVolumes := DefaultVolumes
	t.Cleanup(func() { ainit.StaticConfig.VolumesDir, DefaultVolumes = oldVolumesDir, oldVolumes })
	DefaultVolumes = newVolumeSweeper(t.TempDir(), func() map[uint64]uint64 { return map[uint64]uint64{14: 4} })
	DefaultVolumes.SetLive([]apigen.LiveDeployment{{DeploymentID: 7, VolumeID: 5}, {DeploymentID: 12, VolumeID: 3}, {DeploymentID: 13, VolumeID: 13}})

	dep := containerDeployment(7, 1, apigen.ContainerRuntime{CrossDeploymentMounts: []apigen.CrossDeploymentMount{
		{DeploymentID: 12, ContainerPath: "/moved", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY},
		{DeploymentID: 13, ContainerPath: "/plain", Permission: apigen.FilePermission_FILE_PERMISSION_READ_WRITE},
		{DeploymentID: 14, ContainerPath: "/placed", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY},
	}})
	dep.Deployment.VolumeID = apigen.Some[uint64](5)

	mounts, dataHost, cross := containerMounts(dep)
	if dataHost != "/var/lib/opendeploy-volumes/5/default" {
		t.Fatalf("dataHost = %q, want the directory of volume 5", dataHost)
	}
	want := []ctrd.Mount{
		{Source: "/var/lib/opendeploy-volumes/5/default", Dest: "/data"},
		{Source: "/var/lib/opendeploy-volumes/3/default", Dest: "/moved", ReadOnly: true},
		{Source: "/var/lib/opendeploy-volumes/13/default", Dest: "/plain"},
		{Source: "/var/lib/opendeploy-volumes/4/default", Dest: "/placed", ReadOnly: true},
	}
	if !reflect.DeepEqual(mounts, want) {
		t.Fatalf("mounts = %#v; want %#v", mounts, want)
	}

	r := &containerRunner{mounts: mounts, crossMounts: cross}
	DefaultVolumes.SetLive([]apigen.LiveDeployment{{DeploymentID: 7, VolumeID: 5}, {DeploymentID: 12, VolumeID: 3}, {DeploymentID: 13, VolumeID: 9}})
	want[2].Source = "/var/lib/opendeploy-volumes/9/default"
	if got := r.startMounts(); !reflect.DeepEqual(got, want) {
		t.Fatalf("mounts at the next start = %#v; want %#v", got, want)
	}
	if r.mounts[2].Source != "/var/lib/opendeploy-volumes/13/default" {
		t.Fatalf("a start changed the runner's own mount list: %#v", r.mounts)
	}
}

func TestContainerMountsFallBackToTheSourceIDWithoutALiveList(t *testing.T) {
	oldVolumesDir := ainit.StaticConfig.VolumesDir
	ainit.StaticConfig.VolumesDir = "/var/lib/opendeploy-volumes"
	oldVolumes := DefaultVolumes
	t.Cleanup(func() { ainit.StaticConfig.VolumesDir, DefaultVolumes = oldVolumesDir, oldVolumes })
	DefaultVolumes = newVolumeSweeper(t.TempDir(), func() map[uint64]uint64 { return nil })

	dep := containerDeployment(7, 1, apigen.ContainerRuntime{DefaultVolume: apigen.DefaultVolumeMount{Disabled: true}, CrossDeploymentMounts: []apigen.CrossDeploymentMount{{DeploymentID: 12, ContainerPath: "/shared", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY}}})
	mounts, _, cross := containerMounts(dep)
	if len(mounts) != 1 || mounts[0].Source != "/var/lib/opendeploy-volumes/12/default" {
		t.Fatalf("mounts before a live list = %#v, want the directory named by the source id", mounts)
	}
	r := &containerRunner{mounts: mounts, crossMounts: cross}
	DefaultVolumes.SetLive([]apigen.LiveDeployment{{DeploymentID: 7, VolumeID: 7}, {DeploymentID: 12, VolumeID: 3}})
	if got := r.startMounts(); len(got) != 1 || got[0].Source != "/var/lib/opendeploy-volumes/3/default" {
		t.Fatalf("mounts at the first start after the live list arrived = %#v, want the directory of volume 3", got)
	}
}

func TestContainerRunnerSignalsMissingArtifactOnce(t *testing.T) {
	r := &containerRunner{artifactMissing: make(chan struct{}, 1)}
	r.notifyArtifactMissing()
	r.notifyArtifactMissing()

	select {
	case <-r.ArtifactMissing():
	default:
		t.Fatal("missing artifact was not signaled")
	}
	select {
	case <-r.ArtifactMissing():
		t.Fatal("missing artifact signal was queued more than once")
	default:
	}
}

// TestOnlyServingPlacementClaimsInboundAddress pins the gate that keeps two
// nodes from holding a host route for one instance address. During a cross-node
// rollover the standby runs a full runner on the other node; if it claimed the
// address on startup, traffic originating on each node would reach a different
// container until the cluster map caught up.
//
// The assertion leans on Activate being unavailable off Linux: a runner that
// declines to claim returns nil without reaching it, while one that claims
// surfaces the platform error. Reaching Activate at all is the behaviour under
// test.
func TestOnlyServingPlacementClaimsInboundAddress(t *testing.T) {
	previous := network.Default
	network.SetDefault(network.New(network.GeneratePrefix(), 7))
	t.Cleanup(func() { network.SetDefault(previous) })

	newRunner := func() *containerRunner {
		return &containerRunner{
			deploymentID: 42,
			spaceID:      1,
			networking:   apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL},
			net:          &network.ContainerNet{ContainerID: "opendeploy-42-v3", DeploymentID: 42},
		}
	}

	standby := newRunner()
	if err := standby.claimInboundAddress(standby.getContainerNet()); err != nil {
		t.Fatalf("a placement that is not serving must not claim the address: %v", err)
	}

	serving := newRunner()
	if err := serving.Serve(); err == nil {
		t.Fatal("a serving placement must claim the address (expected the non-linux Activate error)")
	}

	// Host-network deployments have no instance address to claim at all.
	host := newRunner()
	host.networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_HOST
	if err := host.Serve(); err != nil {
		t.Fatalf("host networking must not claim an address: %v", err)
	}
}

func rolloverTestDeployment() *apigen.DeploymentRecord {
	dep := containerDeployment(7, 3, apigen.ContainerRuntime{DefaultVolume: apigen.DefaultVolumeMount{Disabled: true}})
	dep.Deployment.Spec.Container().UpgradeStrategy = apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER
	return dep
}

func newTestCandidate(t *testing.T, store storage.OperatorStore) *containerRunner {
	t.Helper()
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	dep := rolloverTestDeployment()
	r := buildContainerRunner(ctx, cancel, store, nil, opendeployTestInstanceID, 1, dep)
	r.initFreshRun(dep, apigen.PreparerStatus{Artifact: "example/app:v3"}, true)
	return r
}

// TestRolloverCandidatePublishesStatus is the regression guard for a rollover
// candidate that dies during startup. Candidates used to suppress every status
// write to avoid clobbering an incumbent runner, but an instance's config is
// pinned to its version, so a candidate is only ever created when nothing else
// is running for that instance. The suppression bought nothing and cost
// everything: a crash before the readiness signal wrote no status, so no
// notification was published, so the operator never woke to retry and the
// rollout stalled with no trace of why.
func TestRolloverCandidatePublishesStatus(t *testing.T) {
	store := &fakeOperatorStore{}
	r := newTestCandidate(t, store)

	statuses := store.runnerStatuses()
	if len(statuses) != 1 {
		t.Fatalf("status writes after construction = %d, want 1", len(statuses))
	}
	if statuses[0].Status != apigen.RunningStatus_RUNNING_STATUS_STARTING {
		t.Fatalf("initial candidate status = %v, want STARTING", statuses[0].Status)
	}
	if !r.readinessPending.Load() {
		t.Fatal("a candidate must start with the readiness gate closed")
	}

	// A crash before the readiness signal must reach the store, which is both
	// what the FE renders and what wakes the operator.
	r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_CRASHED, 0)
	statuses = store.runnerStatuses()
	if len(statuses) != 2 || statuses[1].Status != apigen.RunningStatus_RUNNING_STATUS_CRASHED {
		t.Fatalf("statuses = %+v, want a published CRASHED", statuses)
	}
}

// TestCandidateReadinessOutcomes pins which failures respawn and which give up.
// A candidate that reports nothing keeps the operator blocked on WaitReady,
// which is deliberate: the operator must not build a second candidate while
// this one is still retrying.
func TestCandidateReadinessOutcomes(t *testing.T) {
	closed := func() {}

	t.Run("container exits before signalling", func(t *testing.T) {
		r := newTestCandidate(t, &fakeOperatorStore{})
		exitDone := make(chan struct{})
		close(exitDone)

		outcome, taskExited, err := r.waitForReadiness(make(chan error), closed, exitDone)
		if outcome != readinessRetry {
			t.Fatalf("outcome = %v, want readinessRetry", outcome)
		}
		if !taskExited || err == nil {
			t.Fatalf("taskExited = %v, err = %v, want true and an error", taskExited, err)
		}
		select {
		case <-r.readyCh:
			t.Fatal("a retryable attempt must not release the operator")
		default:
		}
	})

	t.Run("deadline passes", func(t *testing.T) {
		r := newTestCandidate(t, &fakeOperatorStore{})
		r.readinessDeadline = time.Now().Add(-time.Second)

		outcome, _, err := r.waitForReadiness(make(chan error), closed, make(chan struct{}))
		if outcome != readinessGiveUp || err == nil {
			t.Fatalf("outcome = %v, err = %v, want readinessGiveUp and an error", outcome, err)
		}
	})

	t.Run("signal received", func(t *testing.T) {
		r := newTestCandidate(t, &fakeOperatorStore{})
		ready := make(chan error, 1)
		ready <- nil

		outcome, _, err := r.waitForReadiness(ready, closed, make(chan struct{}))
		if outcome != readinessSignalled || err != nil {
			t.Fatalf("outcome = %v, err = %v, want readinessSignalled", outcome, err)
		}
	})
}

// TestFailReadinessReleasesTheOperator covers giving up: the operator is blocked
// on WaitReady, so abandoning a candidate without notifying it would wedge the
// rollover for good.
func TestFailReadinessReleasesTheOperator(t *testing.T) {
	store := &fakeOperatorStore{}
	r := newTestCandidate(t, store)

	r.failReadiness(errors.New("never became ready"), apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT)

	if r.readinessPending.Load() {
		t.Fatal("giving up must open the readiness gate so no attempt waits on it again")
	}
	if err := r.WaitReady(); err == nil {
		t.Fatal("WaitReady() = nil, want the readiness failure")
	}
	statuses := store.runnerStatuses()
	if got := statuses[len(statuses)-1].Status; got != apigen.RunningStatus_RUNNING_STATUS_CRASHED {
		t.Fatalf("final status = %v, want CRASHED", got)
	}
}

// A candidate that was warming when the agent restarted is still a candidate.
// Publishing RUNNING on reattach is what let the scheduler promote a placement
// that had not reported ready and stop the one that was serving.
func TestReattachedCandidateStaysGatedUntilSignalled(t *testing.T) {
	store := &fakeOperatorStore{}
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	dep := rolloverTestDeployment()
	prev := apigen.RunnerStatus{RunningArtifact: "example/app:v3", Status: apigen.RunningStatus_RUNNING_STATUS_STARTING}
	r := buildContainerRunner(ctx, cancel, store, nil, opendeployTestInstanceID, 1, dep)
	r.status = prev
	r.gateOnReadiness(dep)

	if !r.readinessPending.Load() || time.Until(r.readinessDeadline) <= 0 {
		t.Fatal("a reattached candidate must wait for its readiness signal")
	}

	ready := make(chan error, 1)
	ready <- nil
	signalled, finished := r.settleReadiness(&ctrd.Task{}, nil, ready, func() {}, make(chan struct{}), nil)
	if !signalled || finished {
		t.Fatalf("settleReadiness() = %v, %v, want signalled and not finished", signalled, finished)
	}
	if r.readinessPending.Load() {
		t.Fatal("the signal must open the readiness gate")
	}
	if err := r.WaitReady(); err != nil {
		t.Fatalf("WaitReady() = %v, want nil", err)
	}
	statuses := store.runnerStatuses()
	if len(statuses) != 1 || statuses[0].Status != apigen.RunningStatus_RUNNING_STATUS_RUNNING {
		t.Fatalf("statuses = %+v, want RUNNING published only once the signal arrived", statuses)
	}
}

func TestCandidateThatExitsPublishesItsExitCodeAndNoReason(t *testing.T) {
	store := &fakeOperatorStore{}
	r := newTestCandidate(t, store)
	exitDone := make(chan struct{})
	close(exitDone)
	exitCode := apigen.Some(int32(3))

	signalled, finished := r.settleReadiness(nil, nil, make(chan error), func() {}, exitDone, &exitCode)
	if signalled || finished {
		t.Fatalf("settleReadiness() = %v, %v, want a retry", signalled, finished)
	}
	statuses := store.runnerStatuses()
	last := statuses[len(statuses)-1]
	if last.Status != apigen.RunningStatus_RUNNING_STATUS_CRASHED {
		t.Fatalf("status = %v, want CRASHED", last.Status)
	}
	if !last.ExitCode.Present || last.ExitCode.Value != 3 {
		t.Fatalf("exit code = %+v, want 3", last.ExitCode)
	}
	if last.CrashReason != apigen.CrashReason_CRASH_REASON_UNSPECIFIED {
		t.Fatalf("crash reason = %v, want none for a container that exited on its own", last.CrashReason)
	}
}

func TestReadinessCrashReason(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	dep := rolloverTestDeployment()
	r := buildContainerRunner(ctx, cancel, &fakeOperatorStore{}, nil, opendeployTestInstanceID, 1, dep)

	for _, tc := range []struct {
		name       string
		outcome    readinessOutcome
		taskExited bool
		want       apigen.CrashReason
	}{
		{"deadline passed", readinessGiveUp, false, apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT},
		{"listener failed", readinessRetry, false, apigen.CrashReason_CRASH_REASON_READINESS_LISTENER_FAILED},
		{"container exited", readinessRetry, true, apigen.CrashReason_CRASH_REASON_UNSPECIFIED},
	} {
		if got := r.readinessCrashReason(tc.outcome, tc.taskExited); got != tc.want {
			t.Fatalf("%s: reason = %v, want %v", tc.name, got, tc.want)
		}
	}

	cancel()
	if got := r.readinessCrashReason(readinessGiveUp, false); got != apigen.CrashReason_CRASH_REASON_UNSPECIFIED {
		t.Fatalf("agent shutting down: reason = %v, want none", got)
	}
}

func TestFailReadinessPublishesWhyItGaveUp(t *testing.T) {
	store := &fakeOperatorStore{}
	r := newTestCandidate(t, store)
	r.status.ExitCode = apigen.Some(int32(1))
	r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_CRASHED, 0)

	r.failReadiness(errors.New("timed out"), apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT)

	statuses := store.runnerStatuses()
	last := statuses[len(statuses)-1]
	if last.Status != apigen.RunningStatus_RUNNING_STATUS_CRASHED || last.CrashReason != apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT {
		t.Fatalf("status = %v reason = %v, want CRASHED with READINESS_TIMED_OUT", last.Status, last.CrashReason)
	}
	if !last.ExitCode.Present || last.ExitCode.Value != 1 {
		t.Fatalf("exit code = %+v, want the last attempt's 1", last.ExitCode)
	}

	r.failReadiness(errors.New("timed out"), apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT)
	if got := len(store.runnerStatuses()); got != len(statuses) {
		t.Fatalf("status writes = %d, want %d: the same outcome must not be written twice", got, len(statuses))
	}
}

func TestCrashReasonDoesNotOutliveItsStatus(t *testing.T) {
	store := &fakeOperatorStore{}
	r := newTestCandidate(t, store)

	r.crashed(apigen.CrashReason_CRASH_REASON_NETWORK_RECOVERY_FAILED)
	statuses := store.runnerStatuses()
	last := statuses[len(statuses)-1]
	if last.Status != apigen.RunningStatus_RUNNING_STATUS_CRASHED || last.RunningPid.Present || last.CrashReason != apigen.CrashReason_CRASH_REASON_NETWORK_RECOVERY_FAILED {
		t.Fatalf("status = %+v, want CRASHED with no pid and NETWORK_RECOVERY_FAILED", last)
	}

	for _, next := range []apigen.RunningStatus{
		apigen.RunningStatus_RUNNING_STATUS_STARTING,
		apigen.RunningStatus_RUNNING_STATUS_CRASHED,
		apigen.RunningStatus_RUNNING_STATUS_STOPPED,
	} {
		r.crashed(apigen.CrashReason_CRASH_REASON_NETWORK_PUBLISH_FAILED)
		r.updateStatus(next, 0)
		statuses = store.runnerStatuses()
		if got := statuses[len(statuses)-1].CrashReason; got != apigen.CrashReason_CRASH_REASON_UNSPECIFIED {
			t.Fatalf("reason after %v = %v, want none", next, got)
		}
	}
}

// The readiness directory is bind-mounted into the running container, so
// listening again must reuse it: a recreated directory would not be the one
// the container sees.
func TestResumeReadinessListenerReusesTheMountedDirectory(t *testing.T) {
	// Unix socket paths are short; t.TempDir() is too long on macOS.
	root, err := os.MkdirTemp("/tmp", "odready")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.RemoveAll(root) })
	previous := ainit.StaticConfig.ReadinessDir
	ainit.StaticConfig.ReadinessDir = root
	t.Cleanup(func() { ainit.StaticConfig.ReadinessDir = previous })

	r := newTestCandidate(t, &fakeOperatorStore{})
	if _, err := r.resumeReadinessListener(1); err == nil {
		t.Fatal("resuming without the run's directory must fail so the candidate is restarted")
	}

	first, err := r.startReadinessListener(1)
	if err != nil {
		t.Fatal(err)
	}
	mounted, err := os.Stat(first.dir)
	if err != nil {
		t.Fatal(err)
	}
	first.close()
	// A killed agent leaves its socket file behind.
	sockPath := filepath.Join(first.dir, containerReadinessSocketName)
	if err := os.WriteFile(sockPath, nil, 0o666); err != nil {
		t.Fatal(err)
	}

	resumed, err := r.resumeReadinessListener(1)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(resumed.close)
	after, err := os.Stat(resumed.dir)
	if err != nil {
		t.Fatal(err)
	}
	if !os.SameFile(mounted, after) {
		t.Fatal("the readiness directory was recreated")
	}

	conn, err := net.Dial("unix", sockPath)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := conn.Write([]byte("ready\n")); err != nil {
		t.Fatal(err)
	}
	_ = conn.Close()
	select {
	case err := <-resumed.ready:
		if err != nil {
			t.Fatalf("readiness signal = %v, want nil", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("the resumed listener did not receive the signal")
	}
}

// During a rollover two placements of one deployment reattach at once. The
// sweep each runs must leave the other's container alone and still clear its
// own earlier runs.
func TestOtherPlacementContainers(t *testing.T) {
	ids := []string{
		"opendeploy-24-149-1180-1",
		"opendeploy-24-149-1180-2",
		"opendeploy-24-12-1180-3",
		"opendeploy-24-150-1200-1",
		"opendeploy-24-149-11800-1",
	}
	got := otherPlacementContainers(ids, 24, 1180)
	want := []string{"opendeploy-24-150-1200-1", "opendeploy-24-149-11800-1"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("otherPlacementContainers() = %v, want %v", got, want)
	}
	if prefix := deploymentContainerPrefix(24); prefix != "opendeploy-24-" {
		t.Fatalf("deploymentContainerPrefix(24) = %q", prefix)
	}
}

func TestContainerNetAddresses(t *testing.T) {
	p := network.Prefix{0xfd, 0xab, 0xcd, 0xef, 0x12, 0x34}
	inboundWant, err := p.InboundAddr(5, 7, 0)
	if err != nil {
		t.Fatal(err)
	}
	outboundWant, err := p.OutboundAddr(5, 7, 0, 11, 3)
	if err != nil {
		t.Fatal(err)
	}

	inbound, outbound, err := containerNetAddresses(p, 5, 7, 11, 3)
	if err != nil {
		t.Fatal(err)
	}
	if inbound != inboundWant {
		t.Fatalf("inbound address = %v, want %v", inbound, inboundWant)
	}
	if outbound != outboundWant {
		t.Fatalf("outbound address = %v, want %v", outbound, outboundWant)
	}

	_, nextRun, err := containerNetAddresses(p, 5, 7, 11, 4)
	if err != nil {
		t.Fatal(err)
	}
	if nextRun == outbound {
		t.Fatal("successive runs received the same outbound address")
	}

	// Two instances of one deployment must not share an outbound
	// address. Keying the slot on a version failed here, because moving an
	// instance to another node creates a second placement at the same version.
	_, otherPlacement, err := containerNetAddresses(p, 5, 7, 12, 3)
	if err != nil {
		t.Fatal(err)
	}
	if otherPlacement == outbound {
		t.Fatal("two instances received the same outbound address")
	}
}

func TestContainerNaming(t *testing.T) {
	family := containerFamily(7, 3, 42)
	if family != "opendeploy-7-3-42" {
		t.Fatalf("family = %s", family)
	}
	if id := containerID(family, 5); id != "opendeploy-7-3-42-5" {
		t.Fatalf("id = %s", id)
	}
}

// A container started by a release up to v0.0.635 carries the spec version in
// its id, a number the agent no longer has. A placement finds its containers
// by deployment and instance, and keeps the number its newest one carries.
func TestPlacementContainersIgnoreTheVersionInAnID(t *testing.T) {
	ids := []string{
		"opendeploy-7-3-42-4",
		"opendeploy-7-3-42-12",
		"opendeploy-7-3-42-5",
		"opendeploy-7-3-42-0",
		"opendeploy-7-3-42-x",
		"opendeploy-7-3-421-5",
		"opendeploy-7-9-43-20",
		"opendeploy-8-3-42-30",
		"opendeploy-7-v3",
		"opendeploy-7-3-42-5-1",
	}
	newest, version, run, older := placementContainers(ids, 7, 42)
	if newest != "opendeploy-7-3-42-12" || version != 3 || run != 12 {
		t.Fatalf("newest = %s version %d run %d, want opendeploy-7-3-42-12 version 3 run 12", newest, version, run)
	}
	if want := []string{"opendeploy-7-3-42-4", "opendeploy-7-3-42-5"}; !reflect.DeepEqual(older, want) {
		t.Fatalf("older = %v, want %v", older, want)
	}
	if newest, _, run, older := placementContainers(ids, 7, 44); newest != "" || run != 0 || len(older) != 0 {
		t.Fatalf("a placement with no container found %s run %d and %v", newest, run, older)
	}

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	previous := ainit.StaticConfig.ReadinessDir
	ainit.StaticConfig.ReadinessDir = "/readiness"
	t.Cleanup(func() { ainit.StaticConfig.ReadinessDir = previous })
	dep := containerDeployment(7, 9, apigen.ContainerRuntime{DefaultVolume: apigen.DefaultVolumeMount{Disabled: true}})
	r := buildContainerRunner(ctx, cancel, &fakeOperatorStore{}, nil, 42, 1, dep)
	if id := r.runContainerID(1); id != "opendeploy-7-9-42-1" {
		t.Fatalf("a fresh placement names its first run %s, want the deployment version in it", id)
	}
	r.familyVersion = version
	if id := r.runContainerID(run + 1); id != "opendeploy-7-3-42-13" {
		t.Fatalf("the run after an adopted one is %s, want it in the adopted family", id)
	}
	if dir := r.readinessDir(run); dir != "/readiness/7/3/12" {
		t.Fatalf("readiness directory of the adopted run = %s, want the one mounted into it", dir)
	}
}

type fakeTaskWaiter struct {
	waits    []fakeWait
	statuses []fakeStatus
	waitN    int
	statusN  int
}

type fakeWait struct {
	exit ctrd.ExitStatus
	err  error
}

type fakeStatus struct {
	st  ctrd.TaskStatus
	err error
}

func (f *fakeTaskWaiter) Wait(context.Context) (<-chan ctrd.ExitStatus, error) {
	w := f.waits[min(f.waitN, len(f.waits)-1)]
	f.waitN++
	if w.err != nil {
		return nil, w.err
	}
	ch := make(chan ctrd.ExitStatus, 1)
	ch <- w.exit
	return ch, nil
}

func (f *fakeTaskWaiter) Status(context.Context) (ctrd.TaskStatus, error) {
	s := f.statuses[min(f.statusN, len(f.statuses)-1)]
	f.statusN++
	return s.st, s.err
}

func TestWaitTaskExitResumesAfterStreamLoss(t *testing.T) {
	taskRecheckInterval = time.Millisecond
	taskRecheckWindow = 50 * time.Millisecond
	t.Cleanup(func() { taskRecheckInterval = time.Second; taskRecheckWindow = time.Minute })
	eof := errors.New("rpc error: code = Unavailable desc = error reading from server: EOF")
	code := func(c int32) apigen.Maybe[int32] { return apigen.Some(c) }
	none := apigen.Maybe[int32]{}
	cases := []struct {
		name  string
		task  *fakeTaskWaiter
		want  apigen.Maybe[int32]
		waits int
	}{
		{"clean exit", &fakeTaskWaiter{waits: []fakeWait{{exit: ctrd.ExitStatus{Code: 3}}}}, code(3), 1},
		{"stream error then still running", &fakeTaskWaiter{
			waits:    []fakeWait{{exit: ctrd.ExitStatus{Err: eof}}, {exit: ctrd.ExitStatus{Code: 0}}},
			statuses: []fakeStatus{{st: ctrd.TaskStatus{}}},
		}, code(0), 2},
		{"wait call fails then still running", &fakeTaskWaiter{
			waits:    []fakeWait{{err: eof}, {exit: ctrd.ExitStatus{Code: 5}}},
			statuses: []fakeStatus{{st: ctrd.TaskStatus{}}},
		}, code(5), 2},
		{"exited while disconnected", &fakeTaskWaiter{
			waits:    []fakeWait{{exit: ctrd.ExitStatus{Err: eof}}},
			statuses: []fakeStatus{{st: ctrd.TaskStatus{Stopped: true, ExitCode: 7}}},
		}, code(7), 1},
		{"status unavailable then running", &fakeTaskWaiter{
			waits:    []fakeWait{{exit: ctrd.ExitStatus{Err: eof}}, {exit: ctrd.ExitStatus{Code: 1}}},
			statuses: []fakeStatus{{err: eof}, {err: eof}, {st: ctrd.TaskStatus{}}},
		}, code(1), 2},
		{"task gone", &fakeTaskWaiter{
			waits:    []fakeWait{{exit: ctrd.ExitStatus{Err: eof}}},
			statuses: []fakeStatus{{err: ctrd.ErrNotFound}},
		}, none, 1},
		{"status never recovers", &fakeTaskWaiter{
			waits:    []fakeWait{{exit: ctrd.ExitStatus{Err: eof}}},
			statuses: []fakeStatus{{err: eof}},
		}, none, 1},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got := waitTaskExit(context.Background(), tc.task)
			if got != tc.want {
				t.Fatalf("exit code = %v, want %v", got, tc.want)
			}
			if tc.task.waitN != tc.waits {
				t.Fatalf("wait calls = %d, want %d", tc.task.waitN, tc.waits)
			}
		})
	}
}

func TestWaitTaskExitStopsOnContextCancel(t *testing.T) {
	taskRecheckInterval = time.Hour
	t.Cleanup(func() { taskRecheckInterval = time.Second })
	ctx, cancel := context.WithCancel(context.Background())
	task := &fakeTaskWaiter{
		waits:    []fakeWait{{exit: ctrd.ExitStatus{Err: errors.New("EOF")}}},
		statuses: []fakeStatus{{err: errors.New("unavailable")}},
	}
	done := make(chan apigen.Maybe[int32], 1)
	go func() { done <- waitTaskExit(ctx, task) }()
	cancel()
	select {
	case got := <-done:
		if got.Present {
			t.Fatalf("exit code = %v, want absent", got.Value)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("waitTaskExit did not return after cancel")
	}
}

func otherOwnerForTest(t *testing.T, path string) (uid, gid uint32) {
	t.Helper()
	if os.Geteuid() == 0 {
		return 4242, 4343
	}
	info, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	current := info.Sys().(*syscall.Stat_t).Gid
	groups, err := os.Getgroups()
	if err != nil {
		t.Fatal(err)
	}
	for _, g := range groups {
		if uint32(g) != current {
			return uint32(os.Getuid()), uint32(g)
		}
	}
	return uint32(os.Getuid()), current
}

func TestPrepareMountSourcesGivesTheVolumeToTheContainerUser(t *testing.T) {
	root := t.TempDir()
	r := &containerRunner{ctx: context.Background(), dataVolumeHost: filepath.Join(root, "7", "default")}
	uid, gid := otherOwnerForTest(t, root)

	if err := r.prepareMountSources(uid, gid); err != nil {
		t.Fatalf("prepareMountSources: %v", err)
	}
	info, err := os.Stat(r.dataVolumeHost)
	if err != nil {
		t.Fatalf("volume dir: %v", err)
	}
	st := info.Sys().(*syscall.Stat_t)
	if st.Uid != uid || st.Gid != gid {
		t.Fatalf("volume owner = %d:%d, want %d:%d", st.Uid, st.Gid, uid, gid)
	}

	if err := os.WriteFile(filepath.Join(r.dataVolumeHost, "kept"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	if err := r.prepareMountSources(uid, gid); err != nil {
		t.Fatalf("second prepareMountSources: %v", err)
	}
	if _, err := os.Stat(filepath.Join(r.dataVolumeHost, "kept")); err != nil {
		t.Fatalf("a restart must keep the volume's content: %v", err)
	}
}

func TestPrepareMountSourcesFailsWhenTheOwnerCannotBeSet(t *testing.T) {
	if os.Geteuid() == 0 {
		t.Skip("root can give a directory to any owner")
	}
	r := &containerRunner{ctx: context.Background(), dataVolumeHost: filepath.Join(t.TempDir(), "7", "default")}
	if err := r.prepareMountSources(0, 0); err == nil {
		t.Fatal("a volume that could not be given to the container user must stop the start")
	}
}

func TestPrepareMountSourcesWithoutVolumeOrIssuedTLSDoesNothing(t *testing.T) {
	r := &containerRunner{ctx: context.Background()}
	if err := r.prepareMountSources(1000, 1000); err != nil {
		t.Fatalf("prepareMountSources: %v", err)
	}
}
