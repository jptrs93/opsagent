// Package runner spawns and monitors deployment artifacts. The operator
// creates a Runner when a deployment should start and calls Stop when it
// should stop or be replaced. Container runners own crash-restart with
// exponential backoff. The opendeploy runner handles only the internal
// self deployment.
package runner

import (
	"context"
	"fmt"
	"log/slog"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/util/version"
)

// Runner drives a deployment artifact's process lifecycle. Runners own their
// own goroutines; Stop blocks until the runner has fully stopped and written
// its terminal state to the store. Stop is idempotent.
type Runner interface {
	Stop()
	ArtifactMissing() <-chan struct{}
	// Serve claims the instance's stable inbound address for this placement:
	// its host route and its published host ports. It is idempotent and safe to
	// call before the container exists, so the operator can call it on every
	// update where the target state is RUN_SERVING.
	//
	// A placement that is not serving must not claim the address. On a
	// cross-node rollover the standby runs a full runner on the other node, and
	// activating there on startup would give two nodes a host route for one
	// address until the cluster map caught up — traffic originating on each
	// node reaching a different container.
	Serve() error
}

type RolloverCandidate interface {
	Runner
	WaitReady() error
	// Promote makes the candidate the placement's current run. When serving is
	// true it also claims the instance's stable inbound address and host
	// ports. Under ROLLOVER strategy even a placement's initial start goes
	// through the candidate path, so a standby (or a placement superseded
	// while its candidate warmed) reaches promotion too; those must not claim
	// the deployment-scoped route — Serve makes the claim later, when the
	// target becomes RUN_SERVING.
	Promote(serving bool) error
}

// Create picks the correct runner variant for the deployment and starts it.
// The artifact to execute is taken from status.Preparer.Artifact — the
// operator only calls Create once the instance's preparer has reached READY.
func Create(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, status *apigen.InstanceStatus) Runner {
	var preparer apigen.PreparerStatus
	if status != nil {
		preparer = status.Preparer.Value
	}
	slog.InfoContext(deploymentLogContext(instanceID, dep), fmt.Sprintf("runner.Create artifact=%q version=%d opendeploy=%v",
		preparer.Artifact, dep.Meta.Version, isOpendeploy(dep)))
	if isOpendeploy(dep) {
		return newOpendeployRunnerWithRestart(store, instanceID, dep, preparer)
	}
	return newContainerRunner(store, inputs, instanceID, nodeID, dep, preparer)
}

func CreateRolloverCandidate(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, status *apigen.InstanceStatus) RolloverCandidate {
	var preparer apigen.PreparerStatus
	if status != nil {
		preparer = status.Preparer.Value
	}
	slog.InfoContext(deploymentLogContext(instanceID, dep), fmt.Sprintf("runner.CreateRolloverCandidate artifact=%q version=%d",
		preparer.Artifact, dep.Meta.Version))
	return newRolloverContainerRunner(store, inputs, instanceID, nodeID, dep, preparer)
}

// ReAttachRunning resumes supervision for a deployment whose desired state is
// running. Container runners adopt an existing task by id, or start a fresh task
// when there is nothing to adopt.
//
// The opendeploy self deployment reattaches only when the current process is
// the desired build; otherwise Stopped is returned so the operator waits for
// prepare and then Create (install+restart).
func ReAttachRunning(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, prev apigen.Maybe[apigen.RunnerStatus]) Runner {
	if isOpendeploy(dep) {
		if dep.WorkloadVersion() != version.Version {
			slog.InfoContext(deploymentLogContext(instanceID, dep), fmt.Sprintf(
				"runner.ReAttachRunning: desired opendeploy build %s differs from current process %s", dep.WorkloadVersion(), version.Version))
			return Stopped()
		}
		slog.InfoContext(deploymentLogContext(instanceID, dep), fmt.Sprintf(
			"runner.ReAttachRunning: attaching current opendeploy build prev=[%s]", fmtRunnerStatus(prev)))
		return attachOpendeployRunner(store, instanceID, dep, prev)
	}
	if !prev.Present {
		slog.InfoContext(deploymentLogContext(instanceID, dep), "runner.ReAttachRunning: no previous runner, returning stopped")
		return Stopped()
	}
	slog.InfoContext(deploymentLogContext(instanceID, dep), fmt.Sprintf(
		"runner.ReAttachRunning: reattaching prev=[%s]", fmtRunnerStatus(prev)))
	return reAttachContainerRunner(store, inputs, instanceID, nodeID, dep, prev.Value, containerStartupReattachRunning)
}

// ReAttachRolloverCandidate resumes a rollover candidate that was still waiting
// for its readiness signal when the agent stopped. It adopts the container if
// one survived and starts one if not, and in both cases stays gated on the
// signal exactly as a candidate from CreateRolloverCandidate is.
func ReAttachRolloverCandidate(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, prev apigen.RunnerStatus) RolloverCandidate {
	slog.InfoContext(deploymentLogContext(instanceID, dep), fmt.Sprintf(
		"runner.ReAttachRolloverCandidate: reattaching prev=[%s]", fmtRunnerStatus(apigen.Some(prev))))
	return reAttachRolloverCandidate(store, inputs, instanceID, nodeID, dep, prev)
}

// ReAttachStopped reconciles runtime leftovers for a deployment whose desired
// state is stopped. Container runners may adopt an existing task only to stop
// and delete it; they never start a fresh task from this path.
func ReAttachStopped(store storage.OperatorStore, inputs *runtimeinputs.RuntimeInputs, instanceID, nodeID uint64, dep *apigen.DeploymentRecord, prev apigen.Maybe[apigen.RunnerStatus]) Runner {
	if !prev.Present {
		slog.InfoContext(deploymentLogContext(instanceID, dep), "runner.ReAttachStopped: no previous runner, returning stopped")
		return Stopped()
	}
	slog.InfoContext(deploymentLogContext(instanceID, dep), fmt.Sprintf(
		"runner.ReAttachStopped: reconciling stopped deployment prev=[%s]", fmtRunnerStatus(prev)))
	if isOpendeploy(dep) {
		return Stopped()
	}
	return reAttachContainerRunner(store, inputs, instanceID, nodeID, dep, prev.Value, containerStartupReattachStopped)
}

// Stopped returns a no-op Runner sentinel used when no process is running.
func Stopped() Runner { return stoppedRunner{} }

// IsStopped reports whether r is the Stopped sentinel: nothing has been
// started or reattached for the instance, so a ready preparation may start it.
func IsStopped(r Runner) bool {
	_, stopped := r.(stoppedRunner)
	return stopped
}

type stoppedRunner struct{}

func (stoppedRunner) Stop()                            {}
func (stoppedRunner) ArtifactMissing() <-chan struct{} { return nil }
func (stoppedRunner) Serve() error                     { return nil }

func isOpendeploy(dep *apigen.DeploymentRecord) bool {
	return internaldeploy.IsSelfConfig(dep)
}

func fmtRunnerStatus(r apigen.Maybe[apigen.RunnerStatus]) string {
	if !r.Present {
		return "<nil>"
	}
	return fmt.Sprintf("status=%v pid=%d artifact=%q", r.Value.Status, r.Value.RunningPid.Value, r.Value.RunningArtifact)
}

func runningPid(pid int) apigen.Maybe[uint32] {
	if pid > 0 {
		return apigen.Some(uint32(pid))
	}
	return apigen.Maybe[uint32]{}
}

// deploymentLogContext is the root log context for everything a runner does:
// the component tag plus the instance/deployment identity keys.
func deploymentLogContext(instanceID uint64, dep *apigen.DeploymentRecord) context.Context {
	ctx := logu.AddTag(context.Background(), "Runner")
	ctx = logu.AddKV(ctx, "instance_id", instanceID)
	return logu.AddKV(ctx, "dep", dep.Deployment.ID)
}
