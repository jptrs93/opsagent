package reconciler

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/app/netproxy"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
	"github.com/jptrs93/opsagent/backend/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/lib/wgkey"
)

const evictionTeardownTimeout = 60 * time.Second

// evict stops every workload of an evicted node, removes its containers and
// wipes what the reconciler holds on the machine: the WireGuard and ACME
// account keys, the files of opendeploy-net, the issued TLS material and the
// SSH files of a profile, which leaves sshd configured as it was before.
func (r *Reconciler) evict(ctx context.Context) {
	ctx = logu.AddTag(ctx, "Eviction")
	slog.InfoContext(ctx, fmt.Sprintf("finalized held instances count=%d", r.instances.finalizeAll()))
	r.profiles.release(ctx)
	waitForContainersStopped(ctx, evictionTeardownTimeout)
	removeAllContainers(ctx)
	files := []string{
		filepath.Join(r.cfg.DataDir, wgkey.FileName),
		filepath.Join(r.cfg.DataDir, acmenode.AccountKeyFileName),
	}
	if r.cfg.NetproxyStatePath != "" {
		files = append(files, r.cfg.NetproxyStatePath, filepath.Join(filepath.Dir(r.cfg.NetproxyStatePath), netproxy.CertBundleFileName))
	}
	for _, path := range files {
		if err := os.Remove(path); err != nil && !os.IsNotExist(err) {
			slog.WarnContext(ctx, fmt.Sprintf("removing %s during eviction failed", path), "err", err)
		}
	}
	if err := os.RemoveAll(runtimeinputs.IssuedTLSRoot()); err != nil {
		slog.WarnContext(ctx, "removing issued TLS material during eviction failed", "err", err)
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
