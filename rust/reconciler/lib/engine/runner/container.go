package runner

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net"
	"net/netip"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/ainit"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/imageref"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/nixdocker"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/instancesession"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/metrics"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodesoftware"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/repo/githubcredentials"
	"github.com/jptrs93/opsagent/rust/reconciler/storage"
	"golang.org/x/sys/unix"
)

const (
	containerMinBackoff      = 1 * time.Second
	containerMaxBackoff      = 1 * time.Hour
	containerStableRunWindow = 15 * time.Second

	containerReadinessDefaultTimeout = 10 * time.Minute
	containerReadinessEnvKey         = "OPENDEPLOY_READINESS_SOCK_PATH"
	containerReadinessContainerDir   = "/run/opendeploy"
	containerReadinessSocketName     = "readiness.sock"
	containerReadinessContainerPath  = containerReadinessContainerDir + "/" + containerReadinessSocketName
	containerDefaultDevShmSizeKB     = 64 * 1024

	containerInstanceOrdinal int32 = 0
)

// containerRunner owns the create/start/monitor/respawn/backoff lifecycle of
// one placement's container. The id names the deployment, its version, the
// instance and the run, so reattach can find the task after an opendeploy
// restart.
type containerRunner struct {
	ctx    context.Context
	cancel context.CancelFunc
	done   chan struct{}

	store            storage.OperatorStore
	runtimeInputs    *runtimeinputs.RuntimeInputs
	expectedArtifact string
	instanceID       uint64
	// runsAsAccount is whether the deployment runs as a service account:
	// its container then mounts the session directory of the instance,
	// which the core of the node made.
	runsAsAccount  bool
	deploymentID   uint64
	spaceID        uint64
	deploymentName string
	nodeID         uint64
	containerID    string

	// derived from the deployment version; not part of RunnerStatus.
	user              string
	envVars           map[string]apigen.EnvVar // resolved to "KEY=VALUE" entries at start
	command           []string                 // argv override; empty = image default
	cwd               string                   // process cwd; empty = image default
	mounts            []ctrd.Mount
	crossMounts       []crossMount
	devShmSizeKB      int64
	fileDescLimit     int64
	resources         apigen.ContainerResources
	deploymentVersion uint32
	// familyVersion is the version in this placement's container ids and in
	// the paths of its readiness and resolv.conf directories: the deployment
	// version, or the number an adopted container already carries.
	familyVersion  uint32
	dataVolumeHost string // host dir of the default data volume ("" = disabled)
	readiness      *readinessConfig
	startupMode    containerStartupMode
	networking     apigen.NetworkingConfig

	status apigen.RunnerStatus

	stopping atomic.Bool
	// adopted is closed once a runner reattached to keep its container running
	// has settled what the previous agent process left: its task is set, or the
	// placement is known to have none. Stop waits for it; see awaitAdoption.
	adopted chan struct{}

	// readinessPending marks a rollover candidate that has not reported ready
	// yet. It gates promotion, never status publication: a candidate publishes to
	// its own instance row like any other runner. An instance's config
	// is pinned to its version, so a candidate is only ever created when nothing
	// else is running for that instance and there is no incumbent status to
	// clobber.
	readinessPending atomic.Bool
	// readinessDeadline bounds the wait for the readiness signal across every
	// restart, so a candidate that crash-loops on startup eventually gives up
	// rather than warming up forever behind the placement it should replace.
	readinessDeadline time.Time

	// servingMu guards serving and serialises it against claiming the address,
	// so a Serve call cannot interleave with the start loop's own claim and
	// leave the route installed twice or not at all.
	servingMu sync.Mutex
	serving   bool

	taskMu   sync.Mutex
	task     *ctrd.Task
	sampling *metrics.Registration
	netMu    sync.Mutex
	net      *network.ContainerNet

	readyOnce       sync.Once
	readyCh         chan error
	artifactMissing chan struct{}
}

type readinessConfig struct {
	timeout time.Duration
}

type containerStartupMode int

const (
	containerStartupStartFresh containerStartupMode = iota
	containerStartupReattachRunning
	containerStartupReattachStopped
)

// containerFamily names every container a placement creates on this node;
// containerID appends the run number, so each run (and, through containerd's
// default cgroup path, each cgroup) is unique.
func containerFamily(deploymentID uint64, version uint32, instanceID uint64) string {
	return fmt.Sprintf("%s%d-%d", deploymentContainerPrefix(deploymentID), version, instanceID)
}

// deploymentContainerPrefix starts the id of every container of a deployment,
// whichever placement it belongs to.
func deploymentContainerPrefix(deploymentID uint64) string {
	return fmt.Sprintf("opendeploy-%d-", deploymentID)
}

func containerID(family string, runNumber uint32) string {
	return fmt.Sprintf("%s-%d", family, runNumber)
}

// placementContainers splits the ids of a deployment's containers into the
// newest run of one placement, the placement's other runs, and the version
// its newest id carries. The version in an id is never matched: a running
// container may carry a number nothing else records, so a placement is found
// by its deployment and instance alone.
func placementContainers(ids []string, deploymentID, instanceID uint64) (newest string, version, run uint32, older []string) {
	for _, id := range ids {
		dep, v, instance, n, ok := parseContainerID(id)
		if !ok || dep != deploymentID || instance != instanceID {
			continue
		}
		if n > run {
			if newest != "" {
				older = append(older, newest)
			}
			newest, version, run = id, v, n
			continue
		}
		older = append(older, id)
	}
	return newest, version, run, older
}

func newContainerRunner(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, preparerStatus apigen.PreparerStatus) *containerRunner {
	ctx, cancel := context.WithCancel(deploymentLogContext(instanceID, dep))
	r := buildContainerRunner(ctx, cancel, store, inputs, instanceID, nodeID, dep)
	r.initFreshRun(dep, preparerStatus, false)
	go r.run()
	return r
}

func newRolloverContainerRunner(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, preparerStatus apigen.PreparerStatus) *containerRunner {
	ctx, cancel := context.WithCancel(deploymentLogContext(instanceID, dep))
	r := buildContainerRunner(ctx, cancel, store, inputs, instanceID, nodeID, dep)
	r.initFreshRun(dep, preparerStatus, true)
	go r.run()
	return r
}

// initFreshRun prepares a runner that is about to spawn its first container.
// candidate marks a rollover candidate, which warms up behind whatever is
// serving and must not claim the instance address until it reports ready.
//
// A candidate publishes status from here on exactly like an ordinary runner.
// Suppressing its writes is what used to make a candidate that crashed during
// startup invisible: nothing was recorded, so nothing was notified, so the
// operator never woke to build a replacement and the rollout stalled in silence.
func (r *containerRunner) initFreshRun(dep *apigen.DeploymentRecord, preparerStatus apigen.PreparerStatus, candidate bool) {
	if candidate {
		r.gateOnReadiness(dep)
	}
	r.status = apigen.RunnerStatus{
		RunningArtifact: preparerStatus.Artifact,
		Status:          apigen.RunningStatus_RUNNING_STATUS_STARTING,
		LastRestartAt:   apigen.Some(time.Now()),
	}
	r.writeStatus()
}

func (r *containerRunner) gateOnReadiness(dep *apigen.DeploymentRecord) {
	timeout := containerReadinessTimeout(dep.Deployment.Spec.Container().ReadinessSignal)
	r.readiness = &readinessConfig{timeout: timeout}
	r.readinessDeadline = time.Now().Add(timeout)
	r.readinessPending.Store(true)
	r.readyCh = make(chan error, 1)
}

func reAttachContainerRunner(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, prev apigen.RunnerStatus, mode containerStartupMode) *containerRunner {
	r := buildReAttachedContainerRunner(store, inputs, instanceID, nodeID, dep, prev, mode)
	go r.run()
	return r
}

// reAttachRolloverCandidate resumes a candidate that had not reported ready
// when the agent stopped. The readiness deadline is not persisted, so the
// timeout starts again.
func reAttachRolloverCandidate(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, prev apigen.RunnerStatus) *containerRunner {
	r := buildReAttachedContainerRunner(store, inputs, instanceID, nodeID, dep, prev, containerStartupReattachRunning)
	r.gateOnReadiness(dep)
	go r.run()
	return r
}

func buildReAttachedContainerRunner(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, prev apigen.RunnerStatus, mode containerStartupMode) *containerRunner {
	ctx, cancel := context.WithCancel(deploymentLogContext(instanceID, dep))
	r := buildContainerRunner(ctx, cancel, store, inputs, instanceID, nodeID, dep)
	r.status = prev
	r.startupMode = mode
	r.adopted = make(chan struct{})
	nodeDevices.adopt(instanceID, prev.Devices)
	return r
}

func containerReadinessTimeout(sig apigen.Maybe[apigen.ContainerReadinessSignal]) time.Duration {
	if sig.Present && sig.Value.TimeoutSeconds.Present && sig.Value.TimeoutSeconds.Value > 0 {
		return time.Duration(sig.Value.TimeoutSeconds.Value) * time.Second
	}
	return containerReadinessDefaultTimeout
}

func buildContainerRunner(ctx context.Context, cancel context.CancelFunc, store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord) *containerRunner {
	cfg := dep.Deployment.Spec.Container().Runtime
	// Layering the container family onto the cancellation context keeps it on
	// every log line without repeating it per call; cancel() still reaches the child.
	ctx = logu.AddKV(ctx, "container", containerFamily(dep.Deployment.ID, dep.Version(), instanceID))
	r := &containerRunner{
		ctx:               ctx,
		cancel:            cancel,
		done:              make(chan struct{}),
		artifactMissing:   make(chan struct{}, 1),
		store:             store,
		runtimeInputs:     inputs,
		instanceID:        instanceID,
		deploymentID:      dep.Deployment.ID,
		spaceID:           dep.Deployment.SpaceID,
		deploymentName:    containerDeploymentName(dep),
		nodeID:            nodeID,
		deploymentVersion: dep.Version(),
		familyVersion:     dep.Version(),
		user:              cfg.User,
		envVars:           cfg.EnvVars,
		command:           cfg.OverrideCommand,
		cwd:               cfg.OverrideWorkingDir,
		networking:        dep.Deployment.Spec.Networking,
		resources:         cfg.Resources.Value,
	}
	source := dep.Deployment.Spec.Container().Source.Value
	if source.RemoteImage != nil {
		r.expectedArtifact, _ = imageref.Ref(source.RemoteImage.Image, dep.WorkloadVersion())
	} else if source.NixImageBuild != nil {
		r.expectedArtifact = nixdocker.ImageRef(source.NixImageBuild, dep.WorkloadVersion())
	}
	r.mounts, r.dataVolumeHost, r.crossMounts = containerMounts(dep)
	r.runsAsAccount = dep.Deployment.Spec.ServiceAccount.Present
	if cfg.DevShmSizeKb.Present {
		r.devShmSizeKB = int64(cfg.DevShmSizeKb.Value)
	}
	if cfg.FileDescriptorLimit.Present {
		r.fileDescLimit = int64(cfg.FileDescriptorLimit.Value)
	}
	return r
}

func containerDeploymentName(dep *apigen.DeploymentRecord) string {
	if dep == nil {
		return "<nil>"
	}
	if dep.Deployment.Name != "" {
		return fmt.Sprintf("%d:%d:%s", dep.Deployment.SpaceID, dep.Deployment.PlacementNodeID(), dep.Deployment.Name)
	}
	return fmt.Sprintf("id=%d", dep.Deployment.ID)
}

func (r *containerRunner) ArtifactMissing() <-chan struct{} { return r.artifactMissing }

func (r *containerRunner) WaitReady() error {
	if r.readyCh == nil {
		return nil
	}
	err, ok := <-r.readyCh
	if !ok {
		return nil
	}
	return err
}

// Serve claims the instance's inbound address for this placement. It is
// idempotent, and a no-op before the container network exists: the start loop
// makes the same claim once it has one, so whichever happens second wins.
func (r *containerRunner) Serve() error {
	r.servingMu.Lock()
	defer r.servingMu.Unlock()
	r.serving = true
	return r.claimInboundAddressLocked(r.getContainerNet())
}

// instanceTargetReader is the optional store capability used to re-verify a
// claim against the placement's current target. Both role stores provide it
// through the shared instance cache; test fakes without it skip the check.
type instanceTargetReader interface {
	FetchInstance(instanceID uint64) *apigen.Instance
}

// placementIsServing re-reads this placement's target at claim time. The
// operator's in-memory target can lag a supersession the scheduler has
// already written (subscription delivery is asynchronous), and a stale claim
// is destroyed with the superseded placement's veth on terminate, leaving the
// deployment's inbound address unrouted with nothing left to repair it.
func (r *containerRunner) placementIsServing() bool {
	reader, ok := r.store.(instanceTargetReader)
	if !ok {
		return true
	}
	inst := reader.FetchInstance(r.instanceID)
	return inst != nil && inst.State == apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
}

// claimInboundAddressLocked installs the host route for the stable inbound
// address and takes over the deployment's published host ports. Caller must
// hold servingMu.
func (r *containerRunner) claimInboundAddressLocked(cn *network.ContainerNet) error {
	if !r.serving || cn == nil || !r.virtualNetwork() {
		return nil
	}
	if !r.placementIsServing() {
		return nil
	}
	old := network.Default.CurrentNet(int32(r.deploymentID))
	if old != nil && old.ContainerID == cn.ContainerID {
		return nil
	}
	if err := network.Default.Activate(cn); err != nil {
		return err
	}
	if err := r.publishContainerNet(cn); err != nil {
		if old != nil {
			if rollbackErr := network.Default.Activate(old); rollbackErr != nil {
				return errors.Join(err, fmt.Errorf("restoring previous inbound route: %w", rollbackErr))
			}
		}
		return err
	}
	return nil
}

// claimInboundAddress is the start loop's entry point: it claims the address
// only if this placement is already serving, and does nothing for a standby
// warming up behind another placement.
func (r *containerRunner) claimInboundAddress(cn *network.ContainerNet) error {
	r.servingMu.Lock()
	defer r.servingMu.Unlock()
	return r.claimInboundAddressLocked(cn)
}

// Promote is the rollover candidate's readiness handoff. The run loop has
// already cleared the readiness gate and published RUNNING by this point —
// that write is what tells the scheduler a standby can be made serving. The
// address claim is gated on the placement's target: promoting a candidate
// whose placement is not serving (a standby's initial start, or a placement
// superseded while its candidate warmed) must not steal the deployment-scoped
// inbound route — the superseded placement's teardown would then delete the
// route with its veth, leaving the address unrouted.
func (r *containerRunner) Promote(serving bool) error {
	if !serving {
		return nil
	}
	r.servingMu.Lock()
	defer r.servingMu.Unlock()
	r.serving = true
	return r.claimInboundAddressLocked(r.getContainerNet())
}

func (r *containerRunner) Stop() {
	if !r.stopping.CompareAndSwap(false, true) {
		<-r.done
		return
	}
	r.notifyReady(context.Canceled)
	r.awaitAdoption()

	task := r.getTask()
	if task != nil {
		r.logContainerEvent("stop", r.currentRunNumber(), r.mounts)
		// Graceful: SIGTERM, give the container time to exit (the run loop's
		// monitor wakes on real exit and writes STOPPED), then SIGKILL.
		if err := task.Kill(context.Background(), syscall.SIGTERM); err != nil {
			slog.WarnContext(r.ctx, "sending SIGTERM to container failed", "err", err)
		}
		select {
		case <-r.done:
			r.deleteTask(task)
			return
		case <-time.After(3 * time.Second):
		}
		if err := task.Kill(context.Background(), syscall.SIGKILL); err != nil {
			slog.WarnContext(r.ctx, "sending SIGKILL to container failed", "err", err)
		}
	}
	r.cancel()
	<-r.done
	if task != nil {
		r.deleteTask(task)
	}
	r.cleanupContainerNetState()
}

// awaitAdoption holds Stop back while a reattached runner is still finding the
// container a previous agent process left. Until that is settled the runner
// holds no task, so a Stop that went ahead had nothing to signal, cancelled the
// lookup, and the runner read the cancelled lookup as a placement with no
// container: STOPPED was published over a container that kept running, with its
// network torn down. A runner reattached only to stop its container does that
// itself and returns, so there Stop waits for the run to end.
func (r *containerRunner) awaitAdoption() {
	switch r.startupMode {
	case containerStartupReattachRunning:
		<-r.adopted
	case containerStartupReattachStopped:
		<-r.done
	}
}

func (r *containerRunner) run() {
	defer close(r.done)
	defer nodeDevices.release(r.instanceID)

	crashCount := 0
	hadProcess := false

	if r.startupMode == containerStartupReattachRunning || r.startupMode == containerStartupReattachStopped {
		if task := r.adoptTask(); task != nil {
			r.logContainerEvent("re-attach", r.currentRunNumber(), r.mounts)
			r.setTask(task)
			close(r.adopted)
			if r.startupMode == containerStartupReattachStopped {
				r.status.ExitCode = r.stopAdoptedTask(task)
				r.cleanupDeploymentNetState()
				if r.shouldPublishStopped() {
					r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
				}
				return
			}
			if err := r.recoverContainerNet(); err != nil {
				slog.ErrorContext(r.ctx, "recovering adopted container network failed", "err", err)
				r.status.ExitCode = r.stopAdoptedTask(task)
				r.cleanupDeploymentNetState()
				hadProcess = true
				r.crashed(apigen.CrashReason_CRASH_REASON_NETWORK_RECOVERY_FAILED)
			} else {
				r.registerSampling(task, r.currentRunNumber())
				var exitCode apigen.Maybe[int32]
				exitDone := make(chan struct{})
				go func() {
					exitCode = r.monitorTask(task)
					close(exitDone)
				}()
				running := true
				if r.readinessPending.Load() {
					// An agent restart does not make a warming candidate ready:
					// it keeps STARTING and waits for the signal as before.
					var finished bool
					running, finished = r.resumeReadiness(task, exitDone, &exitCode)
					if finished {
						return
					}
				} else {
					r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING, int(task.Pid()))
				}
				hadProcess = true
				if running {
					<-exitDone
					r.status.ExitCode = exitCode
					kill := task.OOMKill()
					r.deleteTask(task)
					r.setTask(nil)
					r.cleanupContainerNetState()
					if !r.stopping.Load() {
						r.exited(task, kill)
					}
				}
			}
		} else {
			r.logContainerEvent("re-attach-miss", r.currentRunNumber(), r.mounts)
			r.cleanupDeploymentNetState()
			if r.startupMode == containerStartupReattachStopped {
				if r.shouldPublishStopped() {
					r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
				}
				return
			}
			hadProcess = r.status.RunningPid.Present ||
				r.status.Status == apigen.RunningStatus_RUNNING_STATUS_RUNNING ||
				r.status.Status == apigen.RunningStatus_RUNNING_STATUS_STARTING
			close(r.adopted)
		}
	}

	for {
		if r.stopping.Load() {
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
			return
		}
		// Every respawn path loops back through here, so this is what bounds a
		// candidate that never gets far enough to wait for a signal at all — one
		// whose container fails to start, not just one that starts unhealthy.
		if r.readinessPending.Load() && !time.Now().Before(r.readinessDeadline) {
			r.failReadiness(fmt.Errorf("timed out after %s waiting for readiness signal", r.readiness.timeout), apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT)
			return
		}

		// Reattaching an existing process is allowed after withdrawal. Check
		// every new spawn, including retries that never enter the preparer.
		if !r.isNetproxy() {
			if r.expectedArtifact == "" || r.status.RunningArtifact != r.expectedArtifact {
				slog.WarnContext(r.ctx, "cached artifact differs from the assigned source")
				r.notifyArtifactMissing()
				return
			}
			assignment := githubcredentials.Assignment{InstanceID: r.instanceID, DeploymentID: r.deploymentID, Version: r.deploymentVersion}
			if r.runtimeInputs.Sources == nil || r.runtimeInputs.Sources.CheckSource(r.ctx, assignment) != nil {
				slog.WarnContext(r.ctx, "waiting for source availability")
				crashCount++
				if !r.sleepBackoff(crashCount) {
					r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
					return
				}
				continue
			}
		}
		if hadProcess {
			r.status.NumberOfRestarts++
		}
		hadProcess = true
		r.status.LastRestartAt = apigen.Some(time.Now())
		r.status.ExitCode = apigen.Maybe[int32]{}

		// Resolve typed env references at spawn time (values not persisted/logged;
		// updates picked up on respawn).
		env, err := resolveEnv(r.runtimeInputs, r.envVars)
		if err != nil {
			slog.ErrorContext(r.ctx, "resolving env references failed", "err", err)
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_CRASHED, 0)
			crashCount++
			if !r.sleepBackoff(crashCount) {
				r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
				return
			}
			continue
		}
		runNumber := r.status.NumberOfRestarts + 1
		r.containerID = r.runContainerID(runNumber)
		r.removeStaleContainers()
		logDir := apigen.LogWALDeploymentDir(r.deploymentID)
		if mkdirErr := os.MkdirAll(logDir, 0o750); mkdirErr != nil {
			slog.ErrorContext(r.ctx, fmt.Sprintf("creating log wal dir %s failed", logDir), "err", mkdirErr)
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_CRASHED, 0)
			crashCount++
			if !r.sleepBackoff(crashCount) {
				r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
				return
			}
			continue
		}

		mounts := r.startMounts()
		if r.runsAsAccount {
			mounts = append(slices.Clone(mounts), ctrd.Mount{Source: instancesession.HostDir(ainit.StaticConfig.InstanceSessionsDir, r.instanceID), Dest: instancesession.ContainerDir, ReadOnly: true})
			env = append(env, instancesession.SocketEnv+"="+instancesession.ContainerDir+"/"+instancesession.SocketName)
		}
		var cn *network.ContainerNet
		var resolvConfPath string
		readinessActive := r.readiness != nil && r.readinessPending.Load()
		var ready <-chan error
		var closeReady func()
		if readinessActive {
			listener, listenerErr := r.startReadinessListener(runNumber)
			if listenerErr != nil {
				slog.ErrorContext(r.ctx, "starting readiness listener failed", "err", listenerErr)
				r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_CRASHED, 0)
				crashCount++
				if !r.sleepBackoff(crashCount) {
					r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
					return
				}
				continue
			}
			ready = listener.ready
			closeReady = listener.close
			mounts = append(append([]ctrd.Mount{}, mounts...), ctrd.Mount{Source: listener.dir, Dest: containerReadinessContainerDir})
			env = append(env, containerReadinessEnvKey+"="+containerReadinessContainerPath)
		}
		cn, resolvConfPath, err = r.setupContainerNet(runNumber)
		if err != nil {
			slog.ErrorContext(r.ctx, "setting up container network failed", "err", err)
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_CRASHED, 0)
			crashCount++
			if !r.sleepBackoff(crashCount) {
				r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
				return
			}
			continue
		}

		devices, err := r.takeDevices()
		if err != nil {
			if closeReady != nil {
				closeReady()
			}
			r.cleanupContainerNet(cn)
			slog.ErrorContext(r.ctx, "giving the container its devices failed", "err", err)
			r.status.Devices = nil
			r.crashed(apigen.CrashReason_CRASH_REASON_DEVICE_UNAVAILABLE)
			crashCount++
			if !r.sleepBackoff(crashCount) {
				r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
				return
			}
			continue
		}
		r.status.Devices = devices
		cgroup := containerCgroup(r.resources, r.isNetproxy(), cpuCount())

		spec := ctrd.ContainerSpec{
			ID:             r.containerID,
			Image:          r.status.RunningArtifact,
			User:           r.user,
			Env:            env,
			Args:           r.command,
			Cwd:            r.cwd,
			DevShmSizeKB:   r.devShmSizeKB,
			FileDescLimit:  r.fileDescLimit,
			Mounts:         mounts,
			LogDir:         logDir,
			LogVersion:     int32(r.deploymentVersion),
			LogRun:         int32(runNumber),
			ResolvConfPath: resolvConfPath,

			LogDeployment: int32(r.deploymentID),
			LogNode:       int32(r.nodeID),
			LogOrdinal:    containerInstanceOrdinal,

			Cgroup:     &cgroup,
			CDIDevices: cdiNames(devices),

			BeforeStart: r.ensureDataVolume,
		}
		if cn != nil {
			spec.NetnsPath = cn.NetnsPath
		}
		task, err := ctrd.Default.RunTask(r.ctx, spec)
		if err != nil {
			if closeReady != nil {
				closeReady()
			}
			r.cleanupContainerNet(cn)
			slog.ErrorContext(r.ctx, fmt.Sprintf("starting container failed image=%q", spec.Image), "err", err)
			if errors.Is(err, ctrd.ErrImageUnavailable) {
				r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_CRASHED, 0)
				r.notifyArtifactMissing()
				if readinessActive {
					// The operator repairs the artifact and builds a fresh
					// candidate, so this one has nothing left to wait for.
					r.failReadiness(fmt.Errorf("starting container: %w", err), apigen.CrashReason_CRASH_REASON_UNSPECIFIED)
				}
				return
			}
			if errors.Is(err, ctrd.ErrDevice) {
				r.crashed(apigen.CrashReason_CRASH_REASON_DEVICE_UNAVAILABLE)
			} else {
				r.crashed(apigen.CrashReason_CRASH_REASON_START_FAILED)
			}
			crashCount++
			if !r.sleepBackoff(crashCount) {
				r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
				return
			}
			continue
		}

		r.setTask(task)
		r.logContainerEvent("start", runNumber, mounts)
		if cn != nil && !readinessActive {
			// Only the serving placement claims the address. A standby warming up
			// for a cross-node takeover runs a full runner here and must leave the
			// route alone until the primary promotes it.
			if err := r.claimInboundAddress(cn); err != nil {
				slog.ErrorContext(r.ctx, "publishing container network failed", "err", err)
				_ = task.Kill(context.Background(), syscall.SIGTERM)
				r.deleteTask(task)
				r.cleanupContainerNet(cn)
				r.crashed(apigen.CrashReason_CRASH_REASON_NETWORK_PUBLISH_FAILED)
				crashCount++
				if !r.sleepBackoff(crashCount) {
					r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
					return
				}
				continue
			}
		}
		r.registerSampling(task, runNumber)
		// RUNNING is the scheduler's promotion trigger, so a candidate must not
		// publish it before the container has said it is ready — that would hand
		// over the instance address with the readiness gate still closed.
		if readinessActive {
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STARTING, int(task.Pid()))
		} else {
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING, int(task.Pid()))
		}
		startedAt := time.Now()

		var exitCode apigen.Maybe[int32]
		exitDone := make(chan struct{})
		go func() {
			exitCode = r.monitorTask(task)
			close(exitDone)
		}()

		if readinessActive {
			signalled, finished := r.settleReadiness(task, cn, ready, closeReady, exitDone, &exitCode)
			if finished {
				return
			}
			if !signalled {
				crashCount++
				if !r.sleepBackoff(crashCount) {
					r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
					return
				}
				continue
			}
		}

		<-exitDone
		r.status.ExitCode = exitCode
		if closeReady != nil {
			closeReady()
		}

		if r.stopping.Load() {
			// Stop() owns the kill + delete; just record STOPPED and exit.
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
			r.cleanupContainerNet(cn)
			return
		}

		if time.Since(startedAt) >= containerStableRunWindow {
			crashCount = 0
		}
		crashCount++
		r.exited(task, task.OOMKill())
		r.deleteTask(task)
		r.cleanupContainerNet(cn)

		if !r.sleepBackoff(crashCount) {
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
			return
		}
	}
}

func (r *containerRunner) notifyArtifactMissing() {
	select {
	case r.artifactMissing <- struct{}{}:
	default:
	}
}

func (r *containerRunner) monitorTask(task *ctrd.Task) apigen.Maybe[int32] {
	return waitTaskExit(r.ctx, task)
}

type taskWaiter interface {
	Wait(ctx context.Context) (<-chan ctrd.ExitStatus, error)
	Status(ctx context.Context) (ctrd.TaskStatus, error)
}

var (
	taskRecheckInterval = time.Second
	taskRecheckWindow   = time.Minute
)

// What a reattach asks of containerd, as variables so that a test can stand in
// for the daemon.
var (
	listContainerIDs = ctrd.Default.ListContainerIDs
	loadTask         = ctrd.Default.LoadTask
)

var (
	adoptionTimeout       = 10 * time.Second
	adoptionRetryInterval = 5 * time.Second
)

func waitTaskExit(ctx context.Context, task taskWaiter) apigen.Maybe[int32] {
	for {
		exitCh, err := task.Wait(ctx)
		if err == nil {
			select {
			case es := <-exitCh:
				if es.Err == nil {
					return apigen.Some(int32(es.Code))
				}
				err = es.Err
			case <-ctx.Done():
				return apigen.Maybe[int32]{}
			}
		}
		if ctx.Err() != nil {
			return apigen.Maybe[int32]{}
		}
		slog.WarnContext(ctx, "container exit stream lost, re-checking task", "err", err)
		st, ok := recheckTask(ctx, task)
		if !ok {
			return apigen.Maybe[int32]{}
		}
		if st.Stopped {
			slog.InfoContext(ctx, "container exited while its exit stream was down")
			return apigen.Some(int32(st.ExitCode))
		}
		slog.InfoContext(ctx, "container task still running, resuming exit wait")
	}
}

func recheckTask(ctx context.Context, task taskWaiter) (ctrd.TaskStatus, bool) {
	deadline := time.Now().Add(taskRecheckWindow)
	for {
		st, err := task.Status(ctx)
		if err == nil {
			return st, true
		}
		if errors.Is(err, ctrd.ErrNotFound) {
			slog.WarnContext(ctx, "container task gone after exit stream loss", "err", err)
			return ctrd.TaskStatus{}, false
		}
		if time.Now().After(deadline) {
			slog.WarnContext(ctx, "container task status unavailable after exit stream loss, treating as exited", "err", err)
			return ctrd.TaskStatus{}, false
		}
		select {
		case <-time.After(taskRecheckInterval):
		case <-ctx.Done():
			return ctrd.TaskStatus{}, false
		}
	}
}

func (r *containerRunner) stopAdoptedTask(task *ctrd.Task) apigen.Maybe[int32] {
	if task == nil {
		return apigen.Maybe[int32]{}
	}
	r.logContainerEvent("stop", r.currentRunNumber(), r.mounts)
	if err := task.Kill(context.Background(), syscall.SIGTERM); err != nil {
		slog.WarnContext(r.ctx, "sending SIGTERM to adopted container failed", "err", err)
	}
	var exitCode apigen.Maybe[int32]
	exitDone := make(chan struct{})
	go func() {
		exitCode = r.monitorTask(task)
		close(exitDone)
	}()
	exited := false
	select {
	case <-exitDone:
		exited = true
	case <-time.After(3 * time.Second):
		if err := task.Kill(context.Background(), syscall.SIGKILL); err != nil {
			slog.WarnContext(r.ctx, "sending SIGKILL to adopted container failed", "err", err)
		}
		select {
		case <-exitDone:
			exited = true
		case <-time.After(5 * time.Second):
		}
	}
	r.deleteTask(task)
	r.setTask(nil)
	if !exited {
		return apigen.Maybe[int32]{}
	}
	return exitCode
}

func (r *containerRunner) shouldPublishStopped() bool {
	switch r.status.Status {
	case apigen.RunningStatus_RUNNING_STATUS_STOPPED, apigen.RunningStatus_RUNNING_STATUS_NO_DEPLOYMENT:
		return r.status.RunningPid.Present
	default:
		return true
	}
}

func (r *containerRunner) logContainerEvent(action string, runNumber uint32, mounts []ctrd.Mount) {
	counts := countEnvVars(r.envVars)
	slog.InfoContext(r.ctx, fmt.Sprintf(
		"container %s deployment='%s' version=%d run_number=%d mount_paths='%s' dev_shm_size_kb=%d file_descriptor_limit=%d env_plain_count=%d env_config_count=%d env_secret_count=%d env_asset_count=%d",
		action,
		r.deploymentName,
		r.deploymentVersion,
		runNumber,
		formatMountPaths(mounts),
		r.effectiveDevShmSizeKB(),
		r.effectiveFileDescLimit(),
		counts.plain,
		counts.config,
		counts.secret,
		counts.asset,
	))
}

func (r *containerRunner) currentRunNumber() uint32 {
	return r.status.NumberOfRestarts + 1
}

func (r *containerRunner) runContainerID(runNumber uint32) string {
	return containerID(containerFamily(r.deploymentID, r.familyVersion, r.instanceID), runNumber)
}

// adoptTask finds the container a previous agent process left running for this
// placement. Ids carry the run number, so the placement's containers are
// listed rather than an exact name: the restart counter is only persisted
// after the task is created, and a crash in between leaves the container one
// run ahead of the status. The newest run wins, its number is written back,
// the placement keeps the version its id carries, and any older leftovers are
// removed.
//
// Stop waits for a task or confirmation that there is no live workload.
// Neither a cancelled lookup nor a timeout provides that confirmation.
func (r *containerRunner) adoptTask() *ctrd.Task {
	ctx := context.WithoutCancel(r.ctx)
	ids := r.listContainersForAdoption(ctx)
	best, version, bestRun, older := placementContainers(ids, r.deploymentID, r.instanceID)
	for _, id := range older {
		slog.WarnContext(r.ctx, fmt.Sprintf("removing leftover container %s", id))
		removeCtx, cancel := context.WithTimeout(ctx, adoptionTimeout)
		err := ctrd.Default.Remove(removeCtx, id)
		cancel()
		if err != nil {
			slog.WarnContext(r.ctx, "removing leftover container failed", "container", id, "err", err)
		}
	}
	if best != "" {
		r.familyVersion = version
		if task := r.loadTaskForAdoption(ctx, best); task != nil {
			r.status.NumberOfRestarts = bestRun - 1
			r.containerID = best
			return task
		}
		// The container has no live workload. Do not reuse its run number.
		r.status.NumberOfRestarts = max(r.status.NumberOfRestarts, bestRun)
	}
	r.containerID = r.runContainerID(r.currentRunNumber())
	return nil
}

// listContainersForAdoption lists the containers of the deployment and returns
// only once containerd has answered. A listing that failed says nothing about
// whether the placement has a container, so it is never taken for an empty
// one: the runner would publish STOPPED, or start another run, beside a
// container that may still be running. It is asked again until it answers,
// and the runner keeps the status it was reattached with meanwhile.
func (r *containerRunner) listContainersForAdoption(ctx context.Context) []string {
	for {
		listCtx, cancel := context.WithTimeout(ctx, adoptionTimeout)
		ids, err := listContainerIDs(listCtx, deploymentContainerPrefix(r.deploymentID))
		cancel()
		if err == nil {
			return ids
		}
		slog.WarnContext(r.ctx, "listing containers for adoption failed", "retryIn", adoptionRetryInterval, "err", err)
		time.Sleep(adoptionRetryInterval)
	}
}

// Retry the selected run so even a container removed during the lookup
// counts towards the placement's next run number.
func (r *containerRunner) loadTaskForAdoption(ctx context.Context, id string) *ctrd.Task {
	for {
		loadCtx, cancel := context.WithTimeout(ctx, adoptionTimeout)
		task, err := loadTask(loadCtx, id)
		cancel()
		if err == nil {
			return task
		}
		if errors.Is(err, ctrd.ErrNotFound) {
			return nil
		}
		slog.WarnContext(r.ctx, "loading task for adoption failed", "container", id, "retryIn", adoptionRetryInterval, "err", err)
		time.Sleep(adoptionRetryInterval)
	}
}

// PlacementVersion is the config version the newest container of a
// placement was made under, as its id carries it, and whether the placement
// has a container.
func PlacementVersion(ctx context.Context, deploymentID, instanceID uint64) (uint32, bool) {
	ids, err := ctrd.Default.ListContainerIDs(ctx, deploymentContainerPrefix(deploymentID))
	if err != nil {
		return 0, false
	}
	newest, version, _, _ := placementContainers(ids, deploymentID, instanceID)
	return version, newest != ""
}

// removeStaleContainers deletes every container of this placement other than
// the one about to start, so a crash between a task delete and the next
// create never leaves a run behind. No runner stops such a container, so its
// network goes with it here: the veth it would leave holds one of the two
// slots of the deployment. The proxy of an earlier release, met at start, is
// such a container.
func (r *containerRunner) removeStaleContainers() {
	ids, err := ctrd.Default.ListContainerIDs(r.ctx, deploymentContainerPrefix(r.deploymentID))
	if err != nil {
		slog.WarnContext(r.ctx, "listing stale containers failed", "err", err)
	}
	newest, _, _, older := placementContainers(ids, r.deploymentID, r.instanceID)
	for _, id := range append(older, newest) {
		if id != "" && id != r.containerID {
			_ = ctrd.Default.Remove(r.ctx, id)
			r.releaseContainerNetState(id)
		}
	}
}

func (r *containerRunner) registerSampling(task *ctrd.Task, runNumber uint32) {
	reg := metrics.Default.Register(r.ctx, metrics.TargetSpec{
		Key: metrics.TargetKey{
			DeploymentID:      int32(r.deploymentID),
			InstanceID:        int32(r.instanceID),
			Ordinal:           containerInstanceOrdinal,
			DeploymentVersion: int32(r.deploymentVersion),
			Run:               int32(runNumber),
		},
		PID:         task.Pid(),
		CgroupsPath: task.CgroupsPath(),
		HostNetwork: !r.virtualNetwork(),
	})
	r.taskMu.Lock()
	r.sampling = reg
	r.taskMu.Unlock()
}

func (r *containerRunner) closeSampling() {
	r.taskMu.Lock()
	reg := r.sampling
	r.sampling = nil
	r.taskMu.Unlock()
	reg.Close()
}

func (r *containerRunner) effectiveDevShmSizeKB() int64 {
	if r.devShmSizeKB > 0 {
		return r.devShmSizeKB
	}
	return containerDefaultDevShmSizeKB
}

func (r *containerRunner) effectiveFileDescLimit() int64 {
	if r.fileDescLimit > 0 {
		return r.fileDescLimit
	}
	return ctrd.DefaultFileDescriptorLimit
}

type envVarCounts struct {
	plain  int
	config int
	secret int
	asset  int
}

func countEnvVars(env map[string]apigen.EnvVar) envVarCounts {
	var counts envVarCounts
	for _, value := range env {
		if value.Value.Literal != nil {
			counts.plain++
		}
		if value.Value.PlainValue != nil {
			counts.config++
		}
		if value.Value.Secret != nil {
			counts.secret++
		}
		if value.Value.Asset != nil {
			counts.asset++
		}
	}
	return counts
}

func formatMountPaths(mounts []ctrd.Mount) string {
	if len(mounts) == 0 {
		return "-"
	}
	paths := make([]string, 0, len(mounts))
	for _, mount := range mounts {
		mode := "rw"
		if mount.ReadOnly {
			mode = "ro"
		}
		paths = append(paths, fmt.Sprintf("%s->%s(%s)", mount.Source, mount.Dest, mode))
	}
	return strings.Join(paths, ";")
}

func (r *containerRunner) sleepBackoff(crashCount int) bool {
	delay := computeContainerBackoff(crashCount)
	slog.InfoContext(r.ctx, fmt.Sprintf("backoff sleep %s before container respawn after %d crashes", delay, crashCount))
	select {
	case <-r.ctx.Done():
		return false
	case <-time.After(delay):
		return true
	}
}

type readinessListener struct {
	dir   string
	ready <-chan error
	close func()
}

func (r *containerRunner) readinessDir(runNumber uint32) string {
	return filepath.Join(ainit.StaticConfig.ReadinessDir, strconv.FormatUint(r.deploymentID, 10), strconv.FormatUint(uint64(r.familyVersion), 10), strconv.FormatUint(uint64(runNumber), 10))
}

func (r *containerRunner) startReadinessListener(runNumber uint32) (*readinessListener, error) {
	dir := r.readinessDir(runNumber)
	if err := os.RemoveAll(dir); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(dir, 0o777); err != nil {
		return nil, err
	}
	if err := os.Chmod(dir, 0o777); err != nil {
		return nil, err
	}
	return r.listenForReadiness(dir)
}

// resumeReadinessListener listens again for a container that outlived the
// agent. The directory is the container's bind mount, so it has to be the same
// one: only the dead socket in it is replaced.
func (r *containerRunner) resumeReadinessListener(runNumber uint32) (*readinessListener, error) {
	dir := r.readinessDir(runNumber)
	if _, err := os.Stat(dir); err != nil {
		return nil, err
	}
	if err := os.Remove(filepath.Join(dir, containerReadinessSocketName)); err != nil && !os.IsNotExist(err) {
		return nil, err
	}
	return r.listenForReadiness(dir)
}

func (r *containerRunner) listenForReadiness(dir string) (*readinessListener, error) {
	sockPath := filepath.Join(dir, containerReadinessSocketName)
	listener, err := net.Listen("unix", sockPath)
	if err != nil {
		return nil, err
	}
	if err := os.Chmod(sockPath, 0o666); err != nil {
		_ = listener.Close()
		return nil, err
	}
	ready := make(chan error, 1)
	go func() {
		defer close(ready)
		for {
			conn, acceptErr := listener.Accept()
			if acceptErr != nil {
				select {
				case <-r.ctx.Done():
					ready <- r.ctx.Err()
				default:
					if !errors.Is(acceptErr, net.ErrClosed) {
						ready <- acceptErr
					}
				}
				return
			}
			if readinessMessage(conn) {
				ready <- nil
				return
			}
		}
	}()
	return &readinessListener{
		dir:   dir,
		ready: ready,
		close: func() { _ = listener.Close() },
	}, nil
}

func readinessMessage(conn net.Conn) bool {
	defer conn.Close()
	_ = conn.SetReadDeadline(time.Now().Add(5 * time.Second))
	buf := make([]byte, 64)
	n, err := conn.Read(buf)
	if err != nil {
		return false
	}
	return strings.TrimSpace(string(buf[:n])) == "ready"
}

// readinessOutcome is what one startup attempt of a rollover candidate settled.
type readinessOutcome int

const (
	// readinessSignalled: the container reported ready and can be promoted.
	readinessSignalled readinessOutcome = iota
	// readinessRetry: this attempt is over but the deadline has not passed, so
	// the candidate respawns like any other crashed container.
	readinessRetry
	// readinessGiveUp: the candidate will never report ready.
	readinessGiveUp
)

// waitForReadiness blocks until this startup attempt is settled. It reports the
// outcome rather than acting on it: whether a failed attempt is worth retrying
// depends on the deadline, which spans every attempt, not just this one.
func (r *containerRunner) waitForReadiness(ready <-chan error, closeReady func(), exitDone <-chan struct{}) (readinessOutcome, bool, error) {
	defer closeReady()
	timer := time.NewTimer(time.Until(r.readinessDeadline))
	defer timer.Stop()
	select {
	case err, ok := <-ready:
		if !ok {
			return readinessRetry, false, fmt.Errorf("readiness listener closed before signal")
		}
		if err != nil {
			return readinessRetry, false, fmt.Errorf("readiness signal failed: %w", err)
		}
		slog.InfoContext(r.ctx, "container readiness signal received")
		return readinessSignalled, false, nil
	case <-exitDone:
		return readinessRetry, true, fmt.Errorf("container exited before readiness signal")
	case <-timer.C:
		return readinessGiveUp, false, fmt.Errorf("timed out after %s waiting for readiness signal", r.readiness.timeout)
	case <-r.ctx.Done():
		return readinessGiveUp, false, r.ctx.Err()
	}
}

// settleReadiness waits out one startup attempt of a candidate. signalled
// means the container reported ready and RUNNING is published. Otherwise the
// attempt is over and its task and network are gone: finished means the runner
// is done too, and when it is not the caller respawns.
func (r *containerRunner) settleReadiness(task *ctrd.Task, cn *network.ContainerNet, ready <-chan error, closeReady func(), exitDone <-chan struct{}, exitCode *apigen.Maybe[int32]) (signalled, finished bool) {
	outcome, taskExited, readyErr := r.waitForReadiness(ready, closeReady, exitDone)
	if outcome == readinessSignalled {
		r.readinessPending.Store(false)
		r.notifyReady(nil)
		r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING, int(task.Pid()))
		return true, false
	}
	slog.WarnContext(r.ctx, "rollover candidate did not report ready", "err", readyErr)
	if !taskExited {
		_ = task.Kill(context.Background(), syscall.SIGTERM)
	} else if exitCode != nil {
		r.status.ExitCode = *exitCode
	}
	r.deleteTask(task)
	r.setTask(nil)
	r.cleanupContainerNet(cn)
	reason := r.readinessCrashReason(outcome, taskExited)
	if outcome == readinessGiveUp {
		r.failReadiness(readyErr, reason)
		return false, true
	}
	// The deadline has not passed, so this is an ordinary crash: record it and
	// try again. The operator is told nothing yet, so it keeps waiting on this
	// candidate rather than building a second.
	if r.stopping.Load() {
		r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
		return false, true
	}
	r.crashed(reason)
	return false, false
}

func (r *containerRunner) readinessCrashReason(outcome readinessOutcome, taskExited bool) apigen.CrashReason {
	switch {
	case taskExited, r.ctx.Err() != nil:
		return apigen.CrashReason_CRASH_REASON_UNSPECIFIED
	case outcome == readinessGiveUp:
		return apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT
	default:
		return apigen.CrashReason_CRASH_REASON_READINESS_LISTENER_FAILED
	}
}

// resumeReadiness is settleReadiness for a candidate adopted after an agent
// restart. A signal sent while no agent was listening is lost; a container that
// treats the failed send as fatal exits and is respawned like any other.
func (r *containerRunner) resumeReadiness(task *ctrd.Task, exitDone <-chan struct{}, exitCode *apigen.Maybe[int32]) (signalled, finished bool) {
	listener, err := r.resumeReadinessListener(r.currentRunNumber())
	if err != nil {
		slog.ErrorContext(r.ctx, "resuming readiness listener failed", "err", err)
		r.status.ExitCode = r.stopAdoptedTask(task)
		r.cleanupContainerNetState()
		r.crashed(apigen.CrashReason_CRASH_REASON_READINESS_LISTENER_FAILED)
		return false, false
	}
	r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STARTING, int(task.Pid()))
	return r.settleReadiness(task, r.getContainerNet(), listener.ready, listener.close, exitDone, exitCode)
}

// failReadiness abandons a rollover candidate. It releases the operator, which
// is waiting on WaitReady, and records the failure so the instance
// shows a failed rollover rather than sitting at whatever it last published.
func (r *containerRunner) failReadiness(err error, reason apigen.CrashReason) {
	r.readinessPending.Store(false)
	r.notifyReady(err)
	if r.stopping.Load() {
		if r.status.Status != apigen.RunningStatus_RUNNING_STATUS_STOPPED || r.status.RunningPid.Present {
			r.updateStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
		}
		return
	}
	if r.status.Status == apigen.RunningStatus_RUNNING_STATUS_CRASHED && !r.status.RunningPid.Present && r.status.CrashReason == reason {
		return
	}
	r.crashed(reason)
}

func (r *containerRunner) notifyReady(err error) {
	if r.readyCh == nil {
		return
	}
	r.readyOnce.Do(func() {
		r.readyCh <- err
		close(r.readyCh)
	})
}

func computeContainerBackoff(crashCount int) time.Duration {
	if crashCount <= 1 {
		return containerMinBackoff
	}
	delay := containerMinBackoff
	for i := 1; i < crashCount; i++ {
		delay *= 2
		if delay >= containerMaxBackoff {
			return containerMaxBackoff
		}
	}
	return delay
}

func (r *containerRunner) ensureDataVolume(uid, gid uint32) error {
	if r.dataVolumeHost == "" {
		return nil
	}
	if err := os.MkdirAll(r.dataVolumeHost, 0o755); err != nil {
		return fmt.Errorf("creating data volume dir %s: %w", r.dataVolumeHost, err)
	}
	if err := os.Chown(r.dataVolumeHost, int(uid), int(gid)); err != nil {
		return fmt.Errorf("giving data volume dir %s to %d:%d: %w", r.dataVolumeHost, uid, gid, err)
	}
	return nil
}

func (r *containerRunner) deleteTask(task *ctrd.Task) {
	if task == nil {
		return
	}
	r.closeSampling()
	if err := task.Delete(context.Background()); err != nil {
		slog.WarnContext(r.ctx, "deleting container failed", "err", err)
	}
}

func (r *containerRunner) setTask(task *ctrd.Task) {
	r.taskMu.Lock()
	r.task = task
	r.taskMu.Unlock()
}

func (r *containerRunner) getTask() *ctrd.Task {
	r.taskMu.Lock()
	defer r.taskMu.Unlock()
	return r.task
}

func (r *containerRunner) virtualNetwork() bool {
	return r.networking.Mode == apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
}

func (r *containerRunner) inboundAddr() (netip.Addr, error) {
	prefix, ok := network.Default.PrefixValue()
	if !ok {
		return netip.Addr{}, fmt.Errorf("virtual network prefix is not known")
	}
	return prefix.InboundAddr(int32(r.spaceID), r.addressDeployment(), 0)
}

// addressDeployment is the deployment the addresses of the container derive
// from: the deployment itself, and the node for the proxy, so the proxy of
// each node has an address of its own that every node can derive.
func (r *containerRunner) addressDeployment() int32 {
	if r.isNetproxy() {
		return int32(r.nodeID)
	}
	return int32(r.deploymentID)
}

func (r *containerRunner) setupContainerNet(runNumber uint32) (*network.ContainerNet, string, error) {
	if !r.virtualNetwork() {
		return nil, "", nil
	}
	prefix, ok := network.Default.PrefixValue()
	if !ok {
		return nil, "", fmt.Errorf("virtual network prefix is not known")
	}
	inboundAddr, outboundAddr, err := containerNetAddresses(prefix, r.spaceID, r.addressDeployment(), r.instanceID, runNumber)
	if err != nil {
		return nil, "", err
	}
	cn, err := network.Default.SetupContainerNet(network.ContainerNetSpec{
		ContainerID:              r.containerID,
		DeploymentID:             int32(r.deploymentID),
		InboundAddr:              inboundAddr,
		OutboundAddr:             outboundAddr,
		UnprivilegedPortStart:    0,
		SetUnprivilegedPortStart: r.isNetproxy(),
	})
	if err != nil {
		return nil, "", err
	}
	r.setContainerNet(cn)
	resolvConfPath, err := r.writeResolvConf(runNumber)
	if err != nil {
		r.cleanupContainerNet(cn)
		return nil, "", err
	}
	return cn, resolvConfPath, nil
}

// recoverContainerNet rebuilds the network state of a task that outlived the
// agent. Both addresses are derived rather than read back from status: the
// inbound address is a pure function of space, deployment, and ordinal, and the
// outbound one of the instance and run number, all of which this
// runner already holds. Nothing about a surviving task needs to be reported for
// its addresses to be reconstructed.
func (r *containerRunner) recoverContainerNet() error {
	if !r.virtualNetwork() {
		return nil
	}
	inboundAddr, err := r.inboundAddr()
	if err != nil {
		return err
	}
	prefix, ok := network.Default.PrefixValue()
	if !ok {
		return fmt.Errorf("virtual network prefix is not known")
	}
	identity, err := prefix.ParseAddr(inboundAddr)
	if err != nil {
		return fmt.Errorf("parsing derived inbound address %s: %w", inboundAddr, err)
	}
	if !identity.IsInbound() {
		return fmt.Errorf("derived address %s is not an inbound address", inboundAddr)
	}
	if identity.DeploymentID != r.addressDeployment() {
		return fmt.Errorf("derived inbound address %s belongs to deployment %d, not %d", inboundAddr, identity.DeploymentID, r.addressDeployment())
	}
	outboundAddr, err := prefix.OutboundAddr(identity.SpaceID, r.addressDeployment(), identity.Ordinal, int32(r.instanceID), int32(r.currentRunNumber()))
	if err != nil {
		return err
	}
	cn, err := network.Default.RecoverContainerNet(r.containerID, int32(r.deploymentID), inboundAddr, outboundAddr)
	if err != nil {
		return err
	}
	r.setContainerNet(cn)
	r.sweepDeploymentNets()
	// Reclaiming the address is left to Serve: an adopted task only owns the
	// instance address if its placement is the serving one.
	if err := r.claimInboundAddress(cn); err != nil {
		return fmt.Errorf("publishing recovered container network: %w", err)
	}
	slog.InfoContext(r.ctx, fmt.Sprintf("adopted container network recovered inbound=%s outbound=%s v4=%s veth=%s", cn.InboundAddr, cn.OutboundAddr, cn.V4, cn.HostVeth))
	return nil
}

func (r *containerRunner) isNetproxy() bool {
	return r.spaceID == 0 && r.deploymentID == nodesoftware.NetproxyDeploymentID
}

func containerNetAddresses(prefix network.Prefix, spaceID uint64, addressDeployment int32, instanceID uint64, runNumber uint32) (netip.Addr, netip.Addr, error) {
	inboundAddr, err := prefix.InboundAddr(int32(spaceID), addressDeployment, 0)
	if err != nil {
		return netip.Addr{}, netip.Addr{}, err
	}
	outboundAddr, err := prefix.OutboundAddr(int32(spaceID), addressDeployment, 0, int32(instanceID), int32(runNumber))
	if err != nil {
		return netip.Addr{}, netip.Addr{}, err
	}
	return inboundAddr, outboundAddr, nil
}

func (r *containerRunner) writeResolvConf(runNumber uint32) (string, error) {
	if r.isNetproxy() {
		return "", nil
	}
	dns, ok := network.Default.DNSAddr()
	if !ok {
		return "", fmt.Errorf("netproxy DNS address is not known")
	}
	dir := filepath.Join(ainit.StaticConfig.ResolvConfDir, strconv.FormatUint(r.deploymentID, 10), strconv.FormatUint(uint64(r.familyVersion), 10))
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return "", err
	}
	path := filepath.Join(dir, strconv.FormatUint(uint64(runNumber), 10)+".conf")
	content := "nameserver " + dns.String() + "\noptions ndots:1\n"
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		return "", err
	}
	return path, nil
}

func (r *containerRunner) publishContainerNet(cn *network.ContainerNet) error {
	if cn == nil {
		return nil
	}
	if r.isNetproxy() {
		return network.Default.PublishNetproxy(cn)
	}
	if err := network.Default.ApplyHostPorts(int32(r.deploymentID), r.containerID, r.hostPortRules(cn)); err != nil {
		return err
	}
	network.Default.SetCurrentNet(int32(r.deploymentID), cn)
	return nil
}

func (r *containerRunner) hostPortRules(cn *network.ContainerNet) []network.HostPortRule {
	if cn == nil || len(r.networking.PortForwarding) == 0 {
		return nil
	}
	rules := make([]network.HostPortRule, 0, len(r.networking.PortForwarding))
	for _, pf := range r.networking.PortForwarding {
		if pf.HostPort < 1 || pf.HostPort > 65535 || pf.ContainerPort < 1 || pf.ContainerPort > 65535 {
			continue
		}
		proto, ok := portForwardProtocol(pf.Protocol)
		if !ok {
			continue
		}
		rule := network.HostPortRule{
			Protocol:     proto,
			HostPort:     uint16(pf.HostPort),
			TargetPort:   uint16(pf.ContainerPort),
			TargetV6:     cn.InboundAddr,
			TargetV4:     cn.V4,
			SkipLoopback: true,
		}
		allowV4, allowV6 := allowedPrefixes(pf.IpFilter)
		if len(allowV4)+len(allowV6) > 0 {
			rule.Filtered = true
			rule.AllowV4, rule.AllowV6 = allowV4, allowV6
		}
		rules = append(rules, rule)
	}
	return rules
}

func allowedPrefixes(filters []apigen.IpFilter) (v4, v6 []netip.Prefix) {
	for _, f := range filters {
		if f.Mode != apigen.IpFilterMode_IP_FILTER_MODE_ALLOW {
			continue
		}
		prefix := f.Prefix.Prefix()
		if !prefix.IsValid() {
			continue
		}
		if prefix.Addr().Is4() {
			v4 = append(v4, prefix)
		} else {
			v6 = append(v6, prefix)
		}
	}
	return v4, v6
}

func portForwardProtocol(protocol apigen.PortForwardProtocol) (uint8, bool) {
	switch protocol {
	case apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP:
		return unix.IPPROTO_TCP, true
	case apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_UDP:
		return unix.IPPROTO_UDP, true
	default:
		return 0, false
	}
}

func (r *containerRunner) cleanupContainerNet(cn *network.ContainerNet) {
	if cn == nil {
		return
	}
	if err := network.Default.ClearHostPorts(int32(r.deploymentID), cn.ContainerID); err != nil {
		slog.WarnContext(r.ctx, "clearing host ports failed", "err", err)
	}
	network.Default.DropCurrentNet(int32(r.deploymentID), cn.ContainerID)
	network.Default.TeardownContainerNet(cn)
	r.setContainerNet(nil)
}

func (r *containerRunner) cleanupContainerNetState() {
	if cn := r.getContainerNet(); cn != nil {
		r.cleanupContainerNet(cn)
		return
	}
	network.Default.TeardownContainerNetState(r.containerID, int32(r.deploymentID))
}

func (r *containerRunner) cleanupDeploymentNetState() {
	if cn := r.getContainerNet(); cn != nil {
		r.cleanupContainerNet(cn)
		r.sweepDeploymentNets()
		return
	}
	r.releaseContainerNetState(r.containerID)
	r.sweepDeploymentNets()
	r.setContainerNet(nil)
}

// releaseContainerNetState takes down the network of a container this runner
// holds no ContainerNet of: its host ports, its registration, and its veth and
// namespace.
func (r *containerRunner) releaseContainerNetState(containerID string) {
	if err := network.Default.ClearHostPorts(int32(r.deploymentID), containerID); err != nil {
		slog.WarnContext(r.ctx, "clearing host ports failed", "err", err)
	}
	network.Default.DropCurrentNet(int32(r.deploymentID), containerID)
	network.Default.TeardownContainerNetState(containerID, int32(r.deploymentID))
}

// sweepDeploymentNets removes network state the deployment's earlier runs left
// behind. It runs while runners are still reattaching, when another placement
// of the deployment (the other side of a rollover) may not have recovered its
// network yet, so anything that placement still has a container for is left to
// its own runner.
func (r *containerRunner) sweepDeploymentNets() {
	ids, err := listContainerIDs(r.ctx, deploymentContainerPrefix(r.deploymentID))
	if err != nil {
		slog.WarnContext(r.ctx, "listing containers failed, leaving stale network state in place", "err", err)
		return
	}
	network.Default.CleanupContainerNets(int32(r.deploymentID), otherPlacementContainers(ids, r.deploymentID, r.instanceID))
}

func otherPlacementContainers(ids []string, deploymentID, instanceID uint64) []string {
	var others []string
	for _, id := range ids {
		if dep, _, instance, _, ok := parseContainerID(id); !ok || dep != deploymentID || instance != instanceID {
			others = append(others, id)
		}
	}
	return others
}

func (r *containerRunner) setContainerNet(cn *network.ContainerNet) {
	r.netMu.Lock()
	r.net = cn
	r.netMu.Unlock()
}

func (r *containerRunner) getContainerNet() *network.ContainerNet {
	r.netMu.Lock()
	defer r.netMu.Unlock()
	return r.net
}

func (r *containerRunner) updateStatus(status apigen.RunningStatus, pid int) {
	if status == apigen.RunningStatus_RUNNING_STATUS_STOPPED {
		r.status.Devices = nil
	}
	r.status.Status = status
	r.status.RunningPid = runningPid(pid)
	r.status.CrashReason = apigen.CrashReason_CRASH_REASON_UNSPECIFIED
	r.writeStatus()
}

// exited records a run that ended on its own, with what the kernel's OOM
// killer did to it as the reason.
func (r *containerRunner) exited(task *ctrd.Task, kill ctrd.OOMKill) {
	r.status.Status = apigen.RunningStatus_RUNNING_STATUS_CRASHED
	r.status.RunningPid = runningPid(int(task.Pid()))
	r.status.CrashReason = oomCrashReason(kill)
	r.writeStatus()
}

// takeDevices gives the next run the devices its deployment asks for.
func (r *containerRunner) takeDevices() ([]string, error) {
	if len(r.resources.Devices) == 0 {
		return nil, nil
	}
	present, err := readDevices(r.ctx)
	if err != nil {
		return nil, fmt.Errorf("reading the devices of the node: %w", err)
	}
	ids, ok := nodeDevices.take(r.instanceID, r.resources.Devices, present)
	if !ok {
		return nil, errors.New("the node has too few devices that no other instance holds")
	}
	return ids, nil
}

func (r *containerRunner) crashed(reason apigen.CrashReason) {
	r.status.Status = apigen.RunningStatus_RUNNING_STATUS_CRASHED
	r.status.RunningPid = runningPid(0)
	r.status.CrashReason = reason
	r.writeStatus()
}

func (r *containerRunner) writeStatus() {
	r.store.MustWriteInstanceStatus(r.instanceID, func(s *apigen.InstanceStatus) bool {
		s.BumpUpdatedAt()
		s.InstanceID = r.instanceID
		s.Runner = apigen.Some(r.status)
		return true
	})
}

type crossMount struct {
	index        int
	deploymentID uint64
}

func crossMountVolume(deploymentID uint64) uint64 {
	if DefaultVolumes == nil {
		return deploymentID
	}
	return DefaultVolumes.VolumeOf(deploymentID)
}

// The runner is built once and starts its container many times. The live list
// that names a source's volume can arrive after the runner was built, so the
// source of a cross-deployment mount is resolved again at every start.
func (r *containerRunner) startMounts() []ctrd.Mount {
	if len(r.crossMounts) == 0 {
		return r.mounts
	}
	mounts := slices.Clone(r.mounts)
	for _, cross := range r.crossMounts {
		mounts[cross.index].Source = defaultVolumeHostDir(crossMountVolume(cross.deploymentID))
	}
	return mounts
}

// containerMounts builds the container's bind mounts: the default per-deployment
// data volume (unless disabled) followed by any configured mounts. It also
// returns the default volume's host path (empty when disabled) so the runner can
// create it and set its owner before the container starts, and where each
// cross-deployment mount is in the list.
func containerMounts(dep *apigen.DeploymentRecord) ([]ctrd.Mount, string, []crossMount) {
	cfg := dep.Deployment.Spec.Container().Runtime
	var mounts []ctrd.Mount
	var cross []crossMount
	var dataHost string
	if !cfg.DefaultVolume.Disabled {
		dataHost = defaultVolumeHostDir(dep.Deployment.ResolvedVolumeID())
		mounts = append(mounts, ctrd.Mount{
			Source: dataHost,
			Dest:   defaultVolumeDest(cfg.DefaultVolume.ContainerPath),
		})
	}
	for _, m := range cfg.CrossDeploymentMounts {
		cross = append(cross, crossMount{index: len(mounts), deploymentID: m.DeploymentID})
		mounts = append(mounts, ctrd.Mount{
			Source:   defaultVolumeHostDir(crossMountVolume(m.DeploymentID)),
			Dest:     m.ContainerPath,
			ReadOnly: m.Permission != apigen.FilePermission_FILE_PERMISSION_READ_WRITE,
		})
	}
	for _, m := range cfg.Mounts {
		mounts = append(mounts, ctrd.Mount{
			Source:   m.HostPath,
			Dest:     m.ContainerPath,
			ReadOnly: m.Permission != apigen.FilePermission_FILE_PERMISSION_READ_WRITE,
		})
	}
	for _, m := range cfg.AssetMounts {
		hostPath := runtimeinputs.AssetCachePathWithMode(m.Asset.Ref(), m.Permission == apigen.FilePermission_FILE_PERMISSION_READ_EXECUTE)
		mounts = append(mounts, ctrd.Mount{Source: hostPath, Dest: m.ContainerPath, ReadOnly: true})
	}
	implicitMounted := map[string]bool{}
	envKeys := make([]string, 0, len(cfg.EnvVars))
	for key := range cfg.EnvVars {
		envKeys = append(envKeys, key)
	}
	sort.Strings(envKeys)
	for _, key := range envKeys {
		value := cfg.EnvVars[key]
		if value.Value.Asset == nil {
			continue
		}
		ref := value.Value.Asset.Asset.Ref()
		dest := implicitAssetContainerPath(ref)
		if implicitMounted[dest] {
			continue
		}
		implicitMounted[dest] = true
		mounts = append(mounts, ctrd.Mount{Source: runtimeinputs.AssetCachePath(ref), Dest: dest, ReadOnly: true})
	}
	return mounts, dataHost, cross
}

// defaultVolumeHostDir is the host directory bind-mounted as the
// container's default data volume.
func defaultVolumeHostDir(volumeID uint64) string {
	return filepath.Join(ainit.StaticConfig.VolumesDir, strconv.FormatUint(volumeID, 10), "default")
}

func defaultVolumeDest(override string) string {
	if override != "" {
		return override
	}
	return "/data"
}
