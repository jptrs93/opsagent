package reconciler

import (
	"context"
	"fmt"
	"log/slog"
	"slices"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/metrics"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodecapacity"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/runtimebin"
)

// HostDesired is what a node states of its machine: the profile it applies
// and whether it holds the containers capability.
type HostDesired struct {
	NodeVersion uint32 `json:"node_version"`
	// Prefix is the prefix of the cluster network, whose addresses are not
	// addresses of the host.
	Prefix     []byte                         `json:"prefix"`
	Ssh        apigen.Maybe[apigen.SshServer] `json:"ssh"`
	Sudo       apigen.Maybe[apigen.Sudo]      `json:"sudo"`
	Containers bool                           `json:"containers"`
}

// HostStatus is the outcome of a HostDesired once every part of it has one.
// ContainersReady states that the machine holds what the containers
// capability runs on.
type HostStatus struct {
	NodeVersion                   uint32                   `json:"node_version"`
	MissingAccounts               []string                 `json:"missing_accounts"`
	Failures                      apigen.ReconcileFailures `json:"failures"`
	RuntimeVersions               apigen.RuntimeVersions   `json:"runtime_versions"`
	ContainersReady               bool                     `json:"containers_ready"`
	NvidiaDriverVersion           string                   `json:"nvidia_driver_version,omitempty"`
	NvidiaContainerToolkitVersion string                   `json:"nvidia_container_toolkit_version,omitempty"`
}

type HostConfig struct {
	DataDir         string
	UnderlayAddress string
	UnderlayTarget  string
	WgPublicKey     apigen.WgPublicKey
	Facts           func(apigen.NodeFacts)
	Status          func(HostStatus)
	NodeMetrics     metrics.NodeConsumer
	// Runtime installs the container runtime the machine lacks, or brings
	// the one it holds to the pinned versions.
	Runtime func(ctx context.Context) error
}

// Host reconciles what a node holds on its machine whatever it runs: its
// profile and the dependencies of its capabilities. It reads the facts of
// the machine.
type Host struct {
	ctx      context.Context
	cfg      HostConfig
	observer *Observer
	profiles *profiles

	mu      sync.Mutex
	started bool
	wanted  HostDesired
	// runtime is the outcome of the last attempt at the container runtime,
	// and runtimeDone whether the wanted capabilities have one.
	runtimeDone   bool
	runtimeCause  runtimebin.Cause
	nvidiaRead    bool
	nvidiaDriver  string
	nvidiaToolkit string
	kick          chan struct{}
	observeNow    chan struct{}
	reported      *HostStatus
}

// StartHost reports the facts of the machine. It changes nothing on the
// machine until Apply hands it a desired state.
func StartHost(ctx context.Context, cfg HostConfig) *Host {
	ctx = logu.AddTag(ctx, "Host")
	h := &Host{
		ctx:        ctx,
		cfg:        cfg,
		observer:   &Observer{DataDir: cfg.DataDir, UnderlayAddress: cfg.UnderlayAddress, UnderlayTarget: cfg.UnderlayTarget, WgPublicKey: cfg.WgPublicKey},
		kick:       make(chan struct{}, 1),
		observeNow: make(chan struct{}, 1),
	}
	h.profiles = newProfiles(hostSSHFiles, systemSSH{}, hostSudoFiles, systemSudo{}, h.report)
	go h.runFacts(ctx)
	go h.profiles.run(ctx, network.HostAddressPollInterval)
	go h.runRuntime(ctx)
	go h.runNvidia(ctx, nodecapacity.Host)
	return h
}

func (h *Host) Apply(d HostDesired) {
	h.mu.Lock()
	capabilities := !h.started || h.wanted.Containers != d.Containers
	if capabilities {
		h.runtimeDone, h.runtimeCause = false, 0
	}
	first := !h.started
	h.started, h.wanted = true, d
	h.mu.Unlock()
	if first {
		prefix, err := network.ParsePrefix(d.Prefix)
		if err != nil {
			panic(fmt.Sprintf("the first desired state states no cluster prefix: %v", err))
		}
		network.Default.SetPrefix(prefix)
		select {
		case h.observeNow <- struct{}{}:
		default:
		}
		go metrics.RunNode(h.ctx, metrics.DefaultInterval, metrics.OpenDeployRoots(), h.cfg.NodeMetrics)
	}
	profile := apigen.Maybe[apigen.DesiredProfile]{}
	if d.Ssh.Present || d.Sudo.Present {
		profile = apigen.Some(apigen.DesiredProfile{Profile: apigen.NodeProfile{Ssh: d.Ssh, Sudo: d.Sudo}, Version: uint64(d.NodeVersion)})
	}
	h.profiles.want(profile)
	if capabilities {
		select {
		case h.kick <- struct{}{}:
		default:
		}
	}
	h.report()
}

// Evict removes what the profile wrote, which leaves sshd and sudo
// configured as they were before.
func (h *Host) Evict(ctx context.Context) {
	h.profiles.release(ctx)
}

// runtimeRetry is the wait before the container runtime is tried again
// after a failure, which is most often a download that did not finish.
var runtimeRetry = time.Minute

// runRuntime installs the dependencies of the containers capability when
// the node holds it. A failure is reported and tried again.
func (h *Host) runRuntime(ctx context.Context) {
	var retry <-chan time.Time
	for {
		select {
		case <-ctx.Done():
			return
		case <-h.kick:
		case <-retry:
		}
		retry = nil
		h.mu.Lock()
		containers := h.wanted.Containers
		h.mu.Unlock()
		var cause runtimebin.Cause
		if containers {
			if err := h.cfg.Runtime(ctx); err != nil {
				slog.ErrorContext(ctx, "installing the container runtime failed", "err", err)
				cause = runtimebin.CauseOf(err)
				retry = time.After(runtimeRetry)
			}
		}
		h.mu.Lock()
		if h.wanted.Containers == containers {
			h.runtimeDone, h.runtimeCause = true, cause
		}
		h.mu.Unlock()
		h.report()
	}
}

func (h *Host) runNvidia(ctx context.Context, reader nodecapacity.Reader) {
	for {
		h.readNvidia(ctx, reader)
		select {
		case <-ctx.Done():
			return
		case <-time.After(capacityInterval):
		}
	}
}

// The host reports no status before the first read.
func (h *Host) readNvidia(ctx context.Context, reader nodecapacity.Reader) {
	driver, toolkit := reader.NvidiaSoftware(ctx)
	h.mu.Lock()
	changed := !h.nvidiaRead || driver != h.nvidiaDriver || toolkit != h.nvidiaToolkit
	h.nvidiaRead, h.nvidiaDriver, h.nvidiaToolkit = true, driver, toolkit
	h.mu.Unlock()
	if changed {
		h.report()
	}
}

// report states the outcome of the last desired state once the profile and
// the dependencies each have one, and nothing when it is the one last
// reported.
func (h *Host) report() {
	h.mu.Lock()
	defer h.mu.Unlock()
	if !h.started || !h.runtimeDone || !h.nvidiaRead {
		return
	}
	of, sshFailure, sudoFailure, settled := h.profiles.outcome()
	if !settled {
		return
	}
	status := HostStatus{
		NodeVersion:     h.wanted.NodeVersion,
		MissingAccounts: of.Value.MissingAccounts,
		Failures:        apigen.ReconcileFailures{ProfileSsh: uint32(sshFailure), ProfileSudo: uint32(sudoFailure), Dependencies: uint32(h.runtimeCause)},
		RuntimeVersions: runtimebin.Stated(),
		ContainersReady: h.wanted.Containers && h.runtimeCause == 0,

		NvidiaDriverVersion:           h.nvidiaDriver,
		NvidiaContainerToolkitVersion: h.nvidiaToolkit,
	}
	if h.reported != nil && sameHostStatus(*h.reported, status) {
		return
	}
	h.reported = &status
	h.cfg.Status(status)
}

func sameHostStatus(a, b HostStatus) bool {
	return a.NodeVersion == b.NodeVersion && a.RuntimeVersions == b.RuntimeVersions && a.ContainersReady == b.ContainersReady &&
		a.NvidiaDriverVersion == b.NvidiaDriverVersion && a.NvidiaContainerToolkitVersion == b.NvidiaContainerToolkitVersion &&
		slices.Equal(a.MissingAccounts, b.MissingAccounts) && a.Failures == b.Failures
}
