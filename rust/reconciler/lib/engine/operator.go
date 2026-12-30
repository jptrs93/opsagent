package engine

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/goutil/pubsubu"
	"github.com/jptrs93/goutil/timeu"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/deployrules"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/containerimage"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/nixdocker"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/opendeployrelease"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/preparerlog"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/runner"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodesoftware"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/repo/githubcredentials"
	"github.com/jptrs93/opsagent/rust/reconciler/storage"
)

type DeploymentOperator struct {
	GithubCredentials githubcredentials.Provider
	Store             storage.OperatorStore
	OpendeployRelease *opendeployrelease.Preparer
	NixDocker         *nixdocker.Preparer
	RuntimeInputs     *runtimeinputs.RuntimeInputs
	ImageReady        func(context.Context, string) error
}

// isNetproxy reports whether the instance is the proxy of the node, which
// the node runs as deployment 1 in space 0 from its software.
func isNetproxy(cfg *apigen.DeploymentRecord) bool {
	return cfg.Deployment.SpaceID == 0 && cfg.Deployment.ID == nodesoftware.NetproxyDeploymentID
}

func preparerReady(status *apigen.InstanceStatus) bool {
	return status != nil &&
		status.Preparer.Present &&
		status.Preparer.Value.Rollup() == apigen.PreparationStatus_PREPARATION_STATUS_READY
}

func configName(cfg *apigen.DeploymentRecord) string {
	if cfg.Deployment.Name != "" {
		return fmt.Sprintf("%d:%d:%s", cfg.Deployment.SpaceID, cfg.Deployment.PlacementNodeID(), cfg.Deployment.Name)
	}
	return fmt.Sprintf("id=%d", cfg.Deployment.ID)
}

// operatorCtx is the log context every operator-owned goroutine works under:
// the component tag plus the instance/deployment identity keys, so all logs
// for one instance are filterable without repeating attrs per call.
func operatorCtx(instanceID uint64, cfg *apigen.DeploymentRecord) context.Context {
	ctx := logu.AddTag(context.Background(), "DeploymentOperator")
	ctx = logu.AddKV(ctx, "instance_id", instanceID)
	ctx = logu.AddKV(ctx, "dep", cfg.Deployment.ID)
	return logu.AddKV(ctx, "name", configName(cfg))
}

func (op DeploymentOperator) RunAll() {
	deps, ch, unsubscribe := op.Store.MustFetchScheduledSnapshotAndSubscribe(nil)
	subs := &pubsubu.PubSub[[]apigen.InstanceState]{}

	rootCtx := logu.AddTag(context.Background(), "DeploymentOperator")
	slog.InfoContext(rootCtx, fmt.Sprintf("RunAll: snapshot loaded with %d instances", len(deps)))

	running := map[uint64]struct{}{}
	// Subscribe before launching the operator goroutine so TERMINATE/FINALIZED
	// updates cannot be forwarded before the operator is listening.
	start := func(dep apigen.InstanceState) {
		instanceID := dep.Instance.ID
		running[instanceID] = struct{}{}
		sub := subs.Subscribe(func(_, dws []apigen.InstanceState) bool {
			return len(dws) == 1 && dws[0].Instance.ID == instanceID
		})
		state := dep
		go op.Run(sub, &state)
	}

	for _, dep := range deps {
		slog.InfoContext(operatorCtx(dep.Instance.ID, &dep.Config), fmt.Sprintf(
			"RunAll: launching operator from snapshot version=%d targetState=%v hasPreparer=%v hasRunner=%v",
			dep.Config.Version(), dep.Instance.State, dep.Status.Value.Preparer.Present, dep.Status.Value.Runner.Present))
		start(dep)
	}
	go func() {
		defer unsubscribe()
		for {
			batch, ok := <-ch
			if !ok {
				return
			}
			for _, v := range batch {
				if _, ok := running[v.Instance.ID]; !ok {
					slog.InfoContext(operatorCtx(v.Instance.ID, &v.Config), fmt.Sprintf(
						"RunAll: launching operator for new instance version=%d", v.Config.Version()))
					start(v)
					continue
				}
				subs.Notify([]apigen.InstanceState{v})
			}
		}
	}()
}

func (op DeploymentOperator) Run(
	sub *pubsubu.Sub[[]apigen.InstanceState],
	initial *apigen.InstanceState) {
	updates, unsubscribe := sub.Ch, sub.Unsubscribe
	defer func() { unsubscribe() }()
	currentState := *initial

	instanceID := initial.Instance.ID
	nodeID := initial.Instance.NodeID
	config := initial.Config
	status := initial.Status.Value
	target := initial.Instance.State
	ctx := operatorCtx(instanceID, &config)
	slog.InfoContext(ctx, "instance operator started")

	var currentPreparer *prepare.Handle
	var currentRunner runner.Runner
	var candidate runner.RolloverCandidate
	var candidateReady <-chan rolloverCandidateResult
	artifactRepairPending := false
	artifactRepairStarted := false
	// releaseChanged prepares and starts the proxy of the node again: the one
	// instance whose config changes in place, with the release it runs.
	releaseChanged := func() {
		slog.InfoContext(ctx, fmt.Sprintf("Run: the proxy runs another release, preparing version=%d", config.Version()))
		if candidate != nil {
			candidate.Stop()
			candidate = nil
			candidateReady = nil
		}
		if currentRunner != nil {
			currentRunner.Stop()
		}
		currentRunner = runner.Stopped()
		if currentPreparer != nil {
			currentPreparer.Cancel()
		}
		currentPreparer = op.startPreparer(instanceID, &config)
		artifactRepairPending = true
		artifactRepairStarted = false
	}
	shouldRun := target.WantsRunning()
	held, hasContainer := uint32(0), false
	if shouldRun && isNetproxy(&config) {
		held, hasContainer = runner.PlacementVersion(ctx, config.Deployment.ID, instanceID)
	}
	if hasContainer && held != config.Version() {
		releaseChanged()
	} else if shouldRun {
		slog.InfoContext(ctx, fmt.Sprintf("Run: reattaching running preparer preparer=[%s] version=%d",
			fmtPreparerStatus(status.Preparer), config.Version()))
		currentPreparer = op.reAttachPreparer(instanceID, &config, status.Preparer)
		if awaitingReadiness(&config, target, status.Runner) {
			// Reattached as the current runner it would publish RUNNING at once,
			// and the scheduler would promote a placement that is still warming.
			slog.InfoContext(ctx, fmt.Sprintf("Run: reattaching rollover candidate runner=[%s] version=%d",
				fmtRunnerStatus(status.Runner), config.Version()))
			currentRunner = runner.Stopped()
			candidate = runner.ReAttachRolloverCandidate(op.Store, op.RuntimeInputs, instanceID, nodeID, &config, status.Runner.Value)
			candidateReady = waitForRolloverCandidate(candidate)
		} else {
			slog.InfoContext(ctx, fmt.Sprintf("Run: reattaching running runner runner=[%s] version=%d",
				fmtRunnerStatus(status.Runner), config.Version()))
			currentRunner = runner.ReAttachRunning(op.Store, op.RuntimeInputs, instanceID, nodeID, &config, status.Runner)
		}
	} else {
		slog.InfoContext(ctx, fmt.Sprintf("Run: initializing stopped/terminating instance targetState=%v preparer=[%s] runner=[%s] version=%d",
			target, fmtPreparerStatus(status.Preparer), fmtRunnerStatus(status.Runner), config.Version()))
		currentPreparer = prepare.Finished()
		currentRunner = runner.ReAttachStopped(op.Store, op.RuntimeInputs, instanceID, nodeID, &config, status.Runner)
	}
	// A reattached placement that is already serving keeps its address across an
	// agent restart; one that is standing by or draining must not take it.
	if target == apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING {
		if err := currentRunner.Serve(); err != nil {
			slog.WarnContext(ctx, "Run: claiming the instance address on startup failed", "err", err)
		}
	}
	reconcile := func(update apigen.InstanceState) bool {
		currentState = update
		changed := isNetproxy(&update.Config) && update.Config.Version() != config.Version()
		config = update.Config
		status = update.Status.Value
		target = update.Instance.State
		if changed && target.WantsRunning() {
			releaseChanged()
		}
		if artifactRepairPending && status.Preparer.Present && status.Preparer.Value.Rollup() != apigen.PreparationStatus_PREPARATION_STATUS_READY {
			artifactRepairStarted = true
		}
		switch {
		case target == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED:
			slog.InfoContext(ctx, "Run: instance finalized, shutting down")
			currentPreparer.Cancel()
			if candidate != nil {
				candidate.Stop()
			}
			currentRunner.Stop()
			return false
		case target == apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE:
			slog.InfoContext(ctx, "Run: target terminate, stopping runner")
			if candidate != nil {
				candidate.Stop()
				candidate = nil
				candidateReady = nil
			}
			currentRunner.Stop()
			currentRunner = runner.Stopped()
			writeTerminalStopped(op.Store, instanceID, &status)
		case target.WantsRunning() &&
			preparerReady(&status) && runner.IsStopped(currentRunner) && candidate == nil && (!artifactRepairPending || artifactRepairStarted):
			slog.InfoContext(ctx, fmt.Sprintf("Run: preparer ready, creating runner artifact=%q version=%d",
				status.Preparer.Value.Artifact, config.Version()))
			if config.EffectiveUpgradeStrategy() == apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER {
				candidate = runner.CreateRolloverCandidate(op.Store, op.RuntimeInputs, instanceID, nodeID, &config, &status)
				candidateReady = waitForRolloverCandidate(candidate)
				return true
			}
			currentRunner.Stop()
			currentRunner = runner.Create(op.Store, op.RuntimeInputs, instanceID, nodeID, &config, &status)
			artifactRepairPending = false
			artifactRepairStarted = false
		default:
			slog.DebugContext(ctx, "Run: nothing to do on update")
		}
		// Claiming the instance address is driven by target state, not by local
		// readiness, so that only one node ever holds the route. Serve is
		// idempotent, so running it on every serving update also repairs a claim
		// that failed earlier without needing to track that it did.
		if target == apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING {
			if err := currentRunner.Serve(); err != nil {
				slog.WarnContext(ctx, "Run: claiming the instance address failed", "err", err)
			}
		}
		return true
	}

	if !reconcile(*initial) {
		return
	}

	for {
		select {
		case <-currentRunner.ArtifactMissing():
			if !target.WantsRunning() {
				continue
			}
			slog.WarnContext(ctx, fmt.Sprintf("Run: local artifact missing, preparing again version=%d", config.Version()))
			if candidate != nil {
				candidate.Stop()
				candidate = nil
				candidateReady = nil
			}
			currentRunner.Stop()
			currentRunner = runner.Stopped()
			currentPreparer.Cancel()
			currentPreparer = op.startPreparer(instanceID, &config)
			artifactRepairPending = true
			artifactRepairStarted = false
		case result := <-candidateReady:
			if candidate == nil || result.candidate != candidate {
				continue
			}
			if result.err != nil {
				slog.WarnContext(ctx, fmt.Sprintf("Run: rollover candidate failed readiness version=%d", config.Version()), "err", result.err)
				artifactMissing := errors.Is(result.err, ctrd.ErrImageUnavailable)
				candidate.Stop()
				candidate = nil
				candidateReady = nil
				if artifactMissing && target.WantsRunning() {
					currentPreparer.Cancel()
					currentPreparer = op.startPreparer(instanceID, &config)
					artifactRepairPending = true
					artifactRepairStarted = false
				}
				continue
			}
			// The claim is made only for a serving placement; a standby's
			// candidate still becomes the current runner and claims later via
			// Serve when the scheduler flips the target to RUN_SERVING.
			serving := target == apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
			slog.InfoContext(ctx, fmt.Sprintf("Run: rollover candidate ready, promoting candidate version=%d serving=%v", config.Version(), serving))
			if err := candidate.Promote(serving); err != nil {
				slog.WarnContext(ctx, fmt.Sprintf("Run: rollover candidate promotion failed version=%d", config.Version()), "err", err)
				candidate.Stop()
				candidate = nil
				candidateReady = nil
				continue
			}
			slog.InfoContext(ctx, fmt.Sprintf("Run: rollover candidate promoted version=%d", config.Version()))
			currentRunner = candidate
			candidate = nil
			candidateReady = nil
			artifactRepairPending = false
			artifactRepairStarted = false
		case batch, ok := <-updates:
			if !ok {
				slog.ErrorContext(ctx, "operator subscription overflowed; resubscribing and reconciling current state")
				unsubscribe()
				batch, updates, unsubscribe = op.Store.MustFetchScheduledSnapshotAndSubscribe(func(s apigen.InstanceState) bool { return s.Instance.ID == instanceID })
				if len(batch) == 0 {
					finalized := currentState
					finalized.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
					batch = []apigen.InstanceState{finalized}
				}
			}
			for _, update := range batch {
				if !reconcile(update) {
					return
				}
			}
		}
	}
}

func (op DeploymentOperator) startPreparer(instanceID uint64, dep *apigen.DeploymentRecord) *prepare.Handle {
	if dep.WorkloadVersion() == "" {
		prepare.WriteStatus(op.Store, instanceID, dep, prepare.StatusUpdate{Inputs: apigen.InputsStatus_INPUTS_STATUS_FAILED})
		return prepare.Finished()
	}
	handle, ctx := prepare.NewHandle()
	ctx = preparerCtx(ctx, instanceID, dep)
	go func() {
		defer handle.Complete()
		prepare.WriteStatus(op.Store, instanceID, dep, op.prepare(ctx, instanceID, dep))
	}()
	return handle
}

// preparerCtx layers the Preparer tag and identity keys onto a preparation
// run's cancellation context.
func preparerCtx(ctx context.Context, instanceID uint64, dep *apigen.DeploymentRecord) context.Context {
	ctx = logu.AddTag(ctx, "Preparer")
	ctx = logu.AddKV(ctx, "instance_id", instanceID)
	ctx = logu.AddKV(ctx, "dep", dep.Deployment.ID)
	return logu.AddKV(ctx, "name", configName(dep))
}

// prepare runs the two preparation stages in order and returns the terminal
// status. Each stage publishes its own progress as it goes; the caller publishes
// what comes back here.
//
// Inputs run first so a cheap, commonly-failing check (a secret the primary has
// not distributed yet) fails before committing to a build that can take minutes.
// The stages are otherwise independent.
func (op DeploymentOperator) prepare(ctx context.Context, instanceID uint64, dep *apigen.DeploymentRecord) prepare.StatusUpdate {
	log, logPath, err := preparerlog.New(ctx, dep)
	if err != nil {
		slog.ErrorContext(ctx, fmt.Sprintf("creating prepare log file %s failed", logPath), "err", err)
		return prepare.StatusUpdate{Inputs: apigen.InputsStatus_INPUTS_STATUS_FAILED}
	}
	defer log.Close()

	prepare.WriteStatus(op.Store, instanceID, dep, prepare.StatusUpdate{Inputs: apigen.InputsStatus_INPUTS_STATUS_RESOLVING})
	log.Write("resolving runtime inputs")
	if err := op.RuntimeInputs.EnsureReady(ctx, dep); err != nil {
		log.Error("resolving runtime inputs: %v", err)
		return prepare.StatusUpdate{Inputs: apigen.InputsStatus_INPUTS_STATUS_FAILED}
	}
	if err := checkCertificates(op.RuntimeInputs, dep, time.Now()); err != nil {
		log.Error("resolving runtime inputs: %v", err)
		return prepare.StatusUpdate{Inputs: apigen.InputsStatus_INPUTS_STATUS_FAILED}
	}
	log.Write("runtime inputs ready")

	return op.prepareImage(ctx, instanceID, dep, log)
}

// checkCertificates reads each secret that an ingress route of dep names as
// its certificate. A value that is not a certificate and its key, and a
// certificate that does not cover the hostname of its route, fail the
// preparation. No write makes this check, and a version of a secret holds
// one value for good, so no later attempt differs. An expired certificate
// does not fail the preparation: the node serves it as it is.
func checkCertificates(inputs *runtimeinputs.RuntimeInputs, dep *apigen.DeploymentRecord, now time.Time) error {
	for _, cert := range deployrules.CertSecrets(&dep.Deployment.Spec) {
		value, _ := inputs.ResolveSecret(cert.Ref)
		switch result, _ := deployrules.CheckCertificate([]byte(value), cert.Hostname, now); result {
		case apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_NOT_A_CERTIFICATE_AND_KEY:
			return fmt.Errorf("ingress %s: secret %s does not hold a certificate and its key", cert.Hostname, cert.Ref)
		case apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_HOSTNAME_NOT_COVERED:
			return fmt.Errorf("ingress %s: the certificate in secret %s does not cover the hostname", cert.Hostname, cert.Ref)
		}
	}
	return nil
}

// prepareImage runs stage 2. Inputs are ready by the time it is called, so every
// status it publishes carries INPUTS_READY alongside the image progress.
func (op DeploymentOperator) prepareImage(ctx context.Context, instanceID uint64, dep *apigen.DeploymentRecord, log *preparerlog.Log) prepare.StatusUpdate {
	type imagePreparer func(context.Context, *apigen.DeploymentRecord, *preparerlog.Log) (string, apigen.ImageStatus)

	var (
		started apigen.ImageStatus
		run     imagePreparer
	)
	container := dep.Deployment.Spec.Container()
	switch {
	case container != nil && container.Source.Value.NixImageBuild != nil:
		started, run = apigen.ImageStatus_IMAGE_STATUS_BUILDING, op.NixDocker.Prepare
	case isNetproxy(dep):
		started, run = apigen.ImageStatus_IMAGE_STATUS_DOWNLOADING, op.OpendeployRelease.PrepareImage
	case container != nil && container.Source.Value.RemoteImage != nil:
		started = apigen.ImageStatus_IMAGE_STATUS_PULLING
		run = func(ctx context.Context, dep *apigen.DeploymentRecord, log *preparerlog.Log) (string, apigen.ImageStatus) {
			return containerimage.Prepare(ctx, dep, log, op.GithubCredentials)
		}
	default:
		log.Error("no prepare config found")
		return prepare.StatusUpdate{
			Inputs: apigen.InputsStatus_INPUTS_STATUS_READY,
			Image:  apigen.ImageStatus_IMAGE_STATUS_FAILED,
		}
	}

	prepare.WriteStatus(op.Store, instanceID, dep, prepare.StatusUpdate{
		Inputs: apigen.InputsStatus_INPUTS_STATUS_READY,
		Image:  started,
	})
	if !isNetproxy(dep) {
		assignment := githubcredentials.Assignment{InstanceID: instanceID, DeploymentID: dep.Deployment.ID, Version: dep.Version()}
		if op.GithubCredentials == nil || op.GithubCredentials.CheckSource(ctx, assignment) != nil {
			log.Error("source unavailable for this assignment")
			return prepare.StatusUpdate{Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.ImageStatus_IMAGE_STATUS_FAILED}
		}
		ctx = githubcredentials.ForAssignment(ctx, assignment)
	}
	artifact, status := run(ctx, dep, log)
	return prepare.StatusUpdate{
		Artifact: artifact,
		Inputs:   apigen.InputsStatus_INPUTS_STATUS_READY,
		Image:    status,
	}
}

func (op DeploymentOperator) reAttachPreparer(instanceID uint64, dep *apigen.DeploymentRecord, prev apigen.Maybe[apigen.PreparerStatus]) *prepare.Handle {
	ctx := operatorCtx(instanceID, dep)
	if prev.Present && prev.Value.Rollup() == apigen.PreparationStatus_PREPARATION_STATUS_READY {
		// The image check comes first because it is local and decisive: a missing
		// image genuinely needs the artifact rebuilt. Runtime inputs are checked
		// after, so that a primary that is briefly unreachable cannot mask it.
		imageReady := op.ImageReady
		if imageReady == nil {
			imageReady = ctrd.Default.ImageReady
		}
		if err := imageReady(ctx, prev.Value.Artifact); err != nil {
			slog.WarnContext(ctx, fmt.Sprintf("reAttachPreparer: prepared image unavailable, preparing again version=%d artifact=%q", dep.Version(), prev.Value.Artifact), "err", err)
			return op.startPreparer(instanceID, dep)
		}
		if err := op.RuntimeInputs.EnsureReady(ctx, dep); err != nil {
			slog.WarnContext(ctx, fmt.Sprintf("reAttachPreparer: prepared runtime inputs unavailable, retrying in the background version=%d", dep.Version()), "err", err)
			return op.retryRuntimeInputs(instanceID, dep, prev.Value)
		}
		return prepare.Finished()
	}
	if dep.WorkloadVersion() == "" {
		slog.InfoContext(ctx, fmt.Sprintf("reAttachPreparer: no workload version to prepare version=%d", dep.Version()))
		return prepare.Finished()
	}
	// A preparer status that is absent or not READY means this instance has
	// not completed prepare yet.
	return op.startPreparer(instanceID, dep)
}

// newRuntimeInputsBackoff paces runtime input retries: 2s, doubling to a minute.
// No reset duration, so the interval keeps growing for as long as the failure
// lasts rather than snapping back between attempts. A var so tests can shrink it.
var newRuntimeInputsBackoff = func() *timeu.Backoff {
	return timeu.NewExpBackoff(time.Minute, 0)
}

// retryRuntimeInputs keeps fetching an already-prepared instance's runtime
// inputs until they are available, leaving its READY preparer status alone.
//
// The artifact is built and recorded; what failed is input distribution, which
// on a secondary is a request to the primary. Re-preparing cannot help — prepare
// fetches the same inputs from the same place — and it would publish PREPARING
// and then FAILED, a state nothing retries out of, so a secondary that restarted
// while the primary was down stayed failed until someone edited the config. That
// is the ordinary shape of a rollout: the operator starts before the primary
// connection is established, so every instance holding a secret or plain value ref
// fetches against a primary that may not be listening yet.
//
// The retry is load-bearing rather than cosmetic. Nothing else refills the
// in-memory secret and plain value cache — EnsureReady is the only writer, and the
// container runner resolves env references from it on every respawn — so an
// instance that crashed after a failed fetch would otherwise loop on
// unresolvable references indefinitely.
//
// The operator holds the handle as the instance's preparer and cancels the
// loop when the instance is finalized or its artifact has to be prepared again.
//
// The retry publishes the inputs stage, which is why the rollup ranks a READY
// image above a resolving inputs stage: the recorded artifact and the READY
// rollup that gates the runner both survive, and the reason the instance is
// stuck is finally visible instead of being invisible as it was when the
// preparer had only one status to write.
func (op DeploymentOperator) retryRuntimeInputs(instanceID uint64, dep *apigen.DeploymentRecord, prev apigen.PreparerStatus) *prepare.Handle {
	handle, ctx := prepare.NewHandle()
	ctx = preparerCtx(ctx, instanceID, dep)
	// Callers reach here only for an instance whose rollup is READY and whose
	// artifact is present, so the image stage is asserted rather than copied
	// from prev.
	inputsStage := func(inputs apigen.InputsStatus) prepare.StatusUpdate {
		return prepare.StatusUpdate{
			Artifact: prev.Artifact,
			Inputs:   inputs,
			Image:    apigen.ImageStatus_IMAGE_STATUS_READY,
		}
	}
	go func() {
		defer handle.Complete()
		prepare.WriteStatus(op.Store, instanceID, dep, inputsStage(apigen.InputsStatus_INPUTS_STATUS_RESOLVING))
		backoff := newRuntimeInputsBackoff()
		for {
			backoff.WaitWithContext(ctx)
			if ctx.Err() != nil {
				return
			}
			if err := op.RuntimeInputs.EnsureReady(ctx, dep); err != nil {
				if ctx.Err() != nil {
					return
				}
				slog.WarnContext(ctx, fmt.Sprintf("retryRuntimeInputs: still unavailable version=%d waited=%s", dep.Version(), backoff.CurrentDuration), "err", err)
				continue
			}
			slog.InfoContext(ctx, fmt.Sprintf("retryRuntimeInputs: runtime inputs recovered version=%d", dep.Version()))
			prepare.WriteStatus(op.Store, instanceID, dep, inputsStage(apigen.InputsStatus_INPUTS_STATUS_READY))
			return
		}
	}()
	return handle
}

type rolloverCandidateResult struct {
	candidate runner.RolloverCandidate
	err       error
}

// awaitingReadiness reports whether a placement being reattached was still a
// rollover candidate when the agent stopped. Nothing records that directly, so
// it is read from what was last published: under ROLLOVER only a candidate
// publishes STARTING, and a crashed placement that is still standing by has
// not been promoted, so it never reported ready either. A crashed placement
// that is serving has nothing to wait behind and restarts as an ordinary runner.
func awaitingReadiness(config *apigen.DeploymentRecord, target apigen.InstanceTarget, prev apigen.Maybe[apigen.RunnerStatus]) bool {
	if config.EffectiveUpgradeStrategy() != apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER {
		return false
	}
	if !prev.Present {
		return false
	}
	switch prev.Value.Status {
	case apigen.RunningStatus_RUNNING_STATUS_STARTING:
		return true
	case apigen.RunningStatus_RUNNING_STATUS_CRASHED:
		return target == apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY
	default:
		return false
	}
}

func waitForRolloverCandidate(candidate runner.RolloverCandidate) <-chan rolloverCandidateResult {
	ch := make(chan rolloverCandidateResult, 1)
	go func() {
		ch <- rolloverCandidateResult{candidate: candidate, err: candidate.WaitReady()}
	}()
	return ch
}

func writeTerminalStopped(store storage.OperatorStore, instanceID uint64, status *apigen.InstanceStatus) {
	if status != nil && status.Runner.Present && status.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_STOPPED {
		return
	}
	store.MustWriteInstanceStatus(instanceID, func(s *apigen.InstanceStatus) bool {
		if s.Runner.Present && s.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_STOPPED {
			return false
		}
		s.BumpUpdatedAt()
		s.InstanceID = instanceID
		runnerStatus := s.Runner
		if !runnerStatus.Present && status != nil {
			runnerStatus = status.Runner
		}
		next := runnerStatus.Value
		next.Status = apigen.RunningStatus_RUNNING_STATUS_STOPPED
		next.RunningPid = apigen.Maybe[uint32]{}
		s.Runner = apigen.Some(next)
		return true
	})
}

func fmtPreparerStatus(p apigen.Maybe[apigen.PreparerStatus]) string {
	if !p.Present {
		return "<nil>"
	}
	return fmt.Sprintf("status=%v inputs=%v image=%v artifact=%q", p.Value.Rollup(), p.Value.Inputs, p.Value.ImageStage(), p.Value.Artifact)
}

func fmtRunnerStatus(r apigen.Maybe[apigen.RunnerStatus]) string {
	if !r.Present {
		return "<nil>"
	}
	return fmt.Sprintf("status=%v pid=%d artifact=%q", r.Value.Status, r.Value.RunningPid.Value, r.Value.RunningArtifact)
}
