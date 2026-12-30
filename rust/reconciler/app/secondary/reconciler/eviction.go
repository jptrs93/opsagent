package reconciler

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/app/netproxy"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/acmenode"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/runner"
)

const evictionTeardownTimeout = 60 * time.Second

// Rebase stops placements before a new reconciler can adopt them by
// reused ID. Keep the node's credentials, account keys and volumes.
func (r *Reconciler) Rebase(ctx context.Context) error {
	if r.instances.finalizeAll() > 0 {
		waitForContainersStopped(ctx, evictionTeardownTimeout)
	}
	if err := runner.DiscardPlacements(ctx, ctrd.Default); err != nil {
		return err
	}
	_, err := runtimeinputs.RetainAssets(nil)
	return err
}

// evict stops every workload of an evicted node, removes its containers and
// wipes what the reconciler holds on the machine: the ACME account key and
// the files of opendeploy-net.
func (r *Reconciler) evict(ctx context.Context) {
	ctx = logu.AddTag(ctx, "Eviction")
	slog.InfoContext(ctx, fmt.Sprintf("finalized held instances count=%d", r.instances.finalizeAll()))
	waitForContainersStopped(ctx, evictionTeardownTimeout)
	removeAllContainers(ctx)
	files := []string{filepath.Join(r.cfg.DataDir, acmenode.AccountKeyFileName)}
	if r.cfg.NetproxyStatePath != "" {
		files = append(files, r.cfg.NetproxyStatePath, filepath.Join(filepath.Dir(r.cfg.NetproxyStatePath), netproxy.CertBundleFileName))
	}
	for _, path := range files {
		if err := os.Remove(path); err != nil && !os.IsNotExist(err) {
			slog.WarnContext(ctx, fmt.Sprintf("removing %s during eviction failed", path), "err", err)
		}
	}
}

func waitForContainersStopped(ctx context.Context, timeout time.Duration) {
	deadline := time.Now().Add(timeout)
	for {
		states, err := ctrd.Default.ListContainerStates(ctx)
		if err != nil {
			slog.WarnContext(ctx, "listing containers during eviction failed", "err", err)
			return
		}
		running := 0
		for _, st := range states {
			if st.TaskRunning {
				running++
			}
		}
		if running == 0 {
			return
		}
		if time.Now().After(deadline) {
			slog.WarnContext(ctx, fmt.Sprintf("containers still running after %s; removing them forcibly running=%d", timeout, running))
			return
		}
		select {
		case <-ctx.Done():
			return
		case <-time.After(2 * time.Second):
		}
	}
}

func removeAllContainers(ctx context.Context) {
	states, err := ctrd.Default.ListContainerStates(ctx)
	if err != nil {
		return
	}
	for _, st := range states {
		if err := ctrd.Default.Remove(ctx, st.ID); err != nil {
			slog.WarnContext(ctx, fmt.Sprintf("removing container %s during eviction failed", st.ID), "err", err)
			continue
		}
		slog.InfoContext(ctx, fmt.Sprintf("removed container %s", st.ID))
	}
}
