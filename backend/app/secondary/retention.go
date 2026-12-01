package secondary

import (
	"context"
	"fmt"
	"log/slog"
	"time"

	"github.com/jptrs93/goutil/contextu"
	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

// retentionInterval paces the sweep. Nothing depends on it being prompt — it
// reclaims disk and narrows what a stolen secondary disk holds, neither of which is
// urgent — so it is slow enough to be invisible. A var so tests can shrink it.
var retentionInterval = 5 * time.Minute

// runRuntimeInputRetention periodically drops locally held secrets, plain values and
// cached asset files that no instance assigned to this node references any more.
//
// It is the other half of local persistence: keeping runtime inputs across
// restarts is only acceptable if a node also stops holding what it no longer
// needs, so that removing a deployment from a node eventually removes its
// credentials from that node's disk too.
func runRuntimeInputRetention(ctx context.Context, store *state.Service, inputs *runtimeinputs.RuntimeInputs, predicate storage.InstancePredicate, acme *acmenode.Holder) {
	ctx = logu.AddTag(ctx, "Retention")
	for {
		contextu.Sleep(ctx, retentionInterval)
		if ctx.Err() != nil {
			return
		}
		sweepRuntimeInputs(ctx, store, inputs, predicate, acme)
	}
}

func sweepRuntimeInputs(ctx context.Context, store *state.Service, inputs *runtimeinputs.RuntimeInputs, predicate storage.InstancePredicate, acme *acmenode.Holder) {
	states := store.FetchScheduledSnapshot(predicate)

	// The sweep waits while an instance that should run has not finished
	// preparing and starting. It is deliberately all-or-nothing: ids are shared
	// between deployments, so there is no sound way to attribute one to the
	// instance that is settled.
	for i := range states {
		if !instanceQuiescent(&states[i]) {
			slog.DebugContext(ctx, fmt.Sprintf("retention: skipping sweep, instance is mid-transition version=%d", states[i].Config.Meta.Version),
				"instance_id", states[i].Instance.ID)
			return
		}
	}

	secrets := map[apigen.ValueRef]struct{}{}
	plainValues := map[apigen.ValueRef]struct{}{}
	assets := map[apigen.ValueRef]struct{}{}
	issued := map[uint64]struct{}{}
	for i := range states {
		cfg := &states[i].Config
		for _, ref := range runtimeinputs.SecretRefs(cfg) {
			secrets[ref] = struct{}{}
		}
		for _, ref := range runtimeinputs.PlainValueRefs(cfg) {
			plainValues[ref] = struct{}{}
		}
		for _, ref := range runtimeinputs.RequiredAssetRefs(cfg) {
			assets[ref.Ref] = struct{}{}
		}
		if runtimeinputs.IssuedTLSMountOf(cfg) != nil {
			issued[cfg.Deployment.ID] = struct{}{}
		}
	}
	// A certificate the bundle still serves may be under a secret the
	// projection no longer names. It is dropped once the node holds every
	// certificate secret the projection names, so the bundle has moved on.
	certsHeld := true
	if acme != nil {
		for _, ref := range acmenode.Bindings(acme.Get().Attempts) {
			secrets[ref] = struct{}{}
			if _, held := inputs.ResolveSecret(ref); !held {
				certsHeld = false
			}
		}
	}

	if !certsHeld {
		slog.DebugContext(ctx, "retention: keeping every secret, a certificate secret of the projection is not held yet")
	} else if removed, err := inputs.Retain(secrets, plainValues); err != nil {
		slog.WarnContext(ctx, "retention: dropping unreferenced runtime inputs failed", "err", err)
	} else if removed > 0 {
		slog.InfoContext(ctx, fmt.Sprintf("retention: dropped %d unreferenced runtime inputs", removed))
	}

	if removed, err := runtimeinputs.RetainAssets(assets); err != nil {
		slog.WarnContext(ctx, "retention: dropping unreferenced cached assets failed", "err", err)
	} else if removed > 0 {
		slog.InfoContext(ctx, fmt.Sprintf("retention: dropped %d unreferenced cached assets", removed))
	}

	if removed, err := inputs.RetainIssuedTLS(issued); err != nil {
		slog.WarnContext(ctx, "retention: dropping unreferenced issued TLS failed", "err", err)
	} else if removed > 0 {
		slog.InfoContext(ctx, fmt.Sprintf("retention: dropped %d unreferenced issued TLS", removed))
	}

	if removed, err := runtimeinputs.RetainIssuedTLSDirs(issued); err != nil {
		slog.WarnContext(ctx, "retention: dropping unreferenced issued TLS files failed", "err", err)
	} else if removed > 0 {
		slog.InfoContext(ctx, fmt.Sprintf("retention: dropped %d unreferenced issued TLS files", removed))
	}
}

// instanceQuiescent reports whether an instance has finished converging: its
// preparation is ready and a runner has reported for it.
//
// An instance that should not be running is always quiescent: it has no
// container to start, and its own refs are retained regardless because it
// still contributes them.
func instanceQuiescent(state *apigen.InstanceState) bool {
	if !state.Instance.State.WantsRunning() {
		return true
	}
	status := state.Status.Value
	if !status.Preparer.Present || status.Preparer.Value.Rollup() != apigen.PreparationStatus_PREPARATION_STATUS_READY {
		return false
	}
	return status.Runner.Present
}
