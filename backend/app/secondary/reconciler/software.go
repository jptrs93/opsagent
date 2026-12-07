package reconciler

import (
	"bytes"
	"context"
	"fmt"
	"log/slog"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/opendeployrelease"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/util/version"
)

// agentRetry is how soon the reconciler tries a wanted release of the agent
// again after it failed to install it.
const agentRetry = 5 * time.Minute

// RunningAgent is the release of the agent this process runs: its version
// and the SHA-256 of its binary.
func RunningAgent() (apigen.RunningRelease, error) {
	exe, err := os.Executable()
	if err != nil {
		return apigen.RunningRelease{}, err
	}
	sum, err := opendeployrelease.FileSHA256(exe)
	if err != nil {
		return apigen.RunningRelease{}, fmt.Errorf("hashing the binary of the agent: %w", err)
	}
	return apigen.RunningRelease{Version: version.Version, Sha256: sum}, nil
}

// software is the software the node runs and is to run. The agent is
// upgraded outside the instance engine: the binary of the wanted release is
// fetched and checked against its hash, the link the unit runs is moved to
// it, and the unit restarted. The proxy runs as the instance the core makes
// from software.net, and its image is built from a binary with the hash
// that release states.
type software struct {
	releases *opendeployrelease.Preparer
	changed  func()
	// install moves the link of the agent to a binary and restarts its
	// unit.
	install func(ctx context.Context, binary string) error

	mu     sync.Mutex
	agent  apigen.RunningRelease
	wanted apigen.Maybe[apigen.NodeSoftware]
	// failed is the release of the agent the last install failed for, with
	// the reason.
	failed     string
	failure    string
	failedAt   time.Time
	installing string
	// proxy is the last status of the proxy's instance, with the release
	// its instance is of.
	proxy apigen.Maybe[apigen.ProxyStatus]
}

// want takes the software a desired state states.
func (s *software) want(ctx context.Context, wanted apigen.NodeSoftware) {
	s.releases.Want(wanted.Net.Version, wanted.Net.Sha256.Value)
	s.mu.Lock()
	s.wanted = apigen.Some(wanted)
	s.mu.Unlock()
	s.upgradeAgent(ctx)
}

// upgradeAgent installs the wanted release of the agent when it is not the
// one that runs. A release that failed is tried again after agentRetry, or
// at once when another release is wanted.
func (s *software) upgradeAgent(ctx context.Context) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.wanted.Present {
		return
	}
	want := s.wanted.Value.Agent
	switch {
	case want.Version == s.agent.Version, s.installing != "":
		return
	case s.failed == want.Version && time.Since(s.failedAt) < agentRetry:
		return
	}
	s.installing = want.Version
	go func() {
		err := s.installAgent(ctx, want)
		s.mu.Lock()
		s.installing = ""
		if err != nil {
			slog.ErrorContext(ctx, fmt.Sprintf("upgrading the agent to %s failed", want.Version), "err", err)
			s.failed, s.failure, s.failedAt = want.Version, err.Error(), time.Now()
		}
		s.mu.Unlock()
		if err != nil {
			s.changed()
		}
	}()
}

func (s *software) installAgent(ctx context.Context, want apigen.SoftwareRelease) error {
	slog.InfoContext(ctx, fmt.Sprintf("upgrading the agent from %s to %s", s.agent.Version, want.Version))
	binary, err := s.releases.FetchBinary(ctx, want.Version, want.Sha256.Value, func(format string, args ...any) {
		slog.InfoContext(ctx, fmt.Sprintf(format, args...))
	})
	if err != nil {
		return err
	}
	if want.Sha256.Present {
		held, err := opendeployrelease.FileSHA256(binary)
		if err != nil {
			return err
		}
		if !bytes.Equal(held, want.Sha256.Value) {
			return fmt.Errorf("the binary of %s has another hash than the release states", want.Version)
		}
	}
	return s.install(ctx, binary)
}

// proxyStatus takes a status of the proxy's instance, of the release its
// configuration states.
func (s *software) proxyStatus(st apigen.InstanceStatus, config *apigen.DeploymentRecord) {
	if config == nil {
		return
	}
	s.mu.Lock()
	s.proxy = apigen.Some(apigen.ProxyStatus{Version: config.WorkloadVersion(), Preparer: st.Preparer, Runner: st.Runner})
	s.mu.Unlock()
	s.changed()
}

// outcome is how the software of the node stands against what is wanted:
// the status of the proxy and the failures of the agent and of the proxy.
// settled is false while a part has no outcome. The agent has one when it
// runs the wanted release or its install of that release failed. The proxy
// has one when its instance is of the wanted release and runs, crashed, or
// could not be prepared. A node that is told no software has an outcome.
func (s *software) outcome() (proxy apigen.Maybe[apigen.ProxyStatus], failures []apigen.ReconcileFailure, settled bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.wanted.Present {
		return s.proxy, nil, true
	}
	want := s.wanted.Value
	switch {
	case want.Agent.Version == s.agent.Version:
	case s.failed == want.Agent.Version:
		failures = append(failures, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_AGENT, Reason: s.failure})
	default:
		return proxy, nil, false
	}
	if !s.proxy.Present || s.proxy.Value.Version != want.Net.Version {
		return proxy, nil, false
	}
	p := s.proxy.Value
	switch {
	case p.Runner.Present && p.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_RUNNING:
	case p.Runner.Present && p.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_CRASHED:
		failures = append(failures, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: "the proxy crashed"})
	case p.Preparer.Present && (p.Preparer.Value.Inputs == apigen.InputsStatus_INPUTS_STATUS_FAILED ||
		p.Preparer.Value.Image.Present && p.Preparer.Value.Image.Value == apigen.ImageStatus_IMAGE_STATUS_FAILED):
		failures = append(failures, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: "the image of the proxy could not be prepared"})
	default:
		return proxy, nil, false
	}
	return s.proxy, failures, true
}

// installAgentBinary points the link the unit runs at binary and asks
// systemd to restart the unit. The restarted process runs the release.
func installAgentBinary(ctx context.Context, binary string) error {
	if err := atomicSymlink(binary, nodesoftware.SelfBinPath); err != nil {
		return err
	}
	slog.InfoContext(ctx, fmt.Sprintf("linked %s to %s; restarting %s", binary, nodesoftware.SelfBinPath, nodesoftware.SelfUnit))
	return systemctlRestart(ctx, nodesoftware.SelfUnit)
}

func atomicSymlink(src, dst string) error {
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		return fmt.Errorf("creating bin dir: %w", err)
	}
	tmpLink := dst + ".new"
	_ = os.Remove(tmpLink)
	if err := os.Symlink(src, tmpLink); err != nil {
		return fmt.Errorf("creating symlink: %w", err)
	}
	if err := os.Rename(tmpLink, dst); err != nil {
		_ = os.Remove(tmpLink)
		return fmt.Errorf("atomic rename: %w", err)
	}
	return nil
}

func systemctlRestart(ctx context.Context, unit string) error {
	args := []string{"/usr/bin/systemd-run", "--no-block", "/usr/bin/systemctl", "restart", unit}
	if os.Geteuid() != 0 {
		args = append([]string{"sudo", "-n"}, args...)
	}
	out, err := exec.CommandContext(ctx, args[0], args[1:]...).CombinedOutput()
	if err != nil {
		return fmt.Errorf("systemd-run restart %s: %w: %s", unit, err, strings.TrimSpace(string(out)))
	}
	return nil
}
