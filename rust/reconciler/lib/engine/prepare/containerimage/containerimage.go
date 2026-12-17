// Package containerimage pulls registry images into OpenDeploy's containerd
// image store.
package containerimage

import (
	"context"
	"fmt"
	"log/slog"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/imageref"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/preparerlog"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/repo/githubcredentials"
)

// Prepare pulls and unpacks a registry image for immediate use by the
// container runner.
func Prepare(ctx context.Context, dep *apigen.DeploymentRecord, log *preparerlog.Log, credentials githubcredentials.Provider) (string, apigen.ImageStatus) {
	container := dep.Deployment.Spec.Container()
	version := dep.WorkloadVersion()
	logPath := dep.PrepareOutputPath()
	ref, err := imageref.Ref(container.Source.Value.RemoteImage.Image, version)
	if err != nil {
		slog.ErrorContext(ctx, fmt.Sprintf("container image ref %q invalid", container.Source.Value.RemoteImage.Image), "err", err)
		return "", apigen.ImageStatus_IMAGE_STATUS_FAILED
	}
	slog.InfoContext(ctx, fmt.Sprintf("image pull of %s starting, logging to %s", ref, logPath))

	log.Write("pulling image %s", ref)

	resolved, err := ctrd.Default.Pull(ctx, ref, credentials)
	if err != nil {
		slog.ErrorContext(ctx, fmt.Sprintf("image pull of %s failed", ref), "err", err)
		log.Error("pulling image: %v", err)
		return "", apigen.ImageStatus_IMAGE_STATUS_FAILED
	}
	log.Write("pulled image %s", resolved)
	return resolved, apigen.ImageStatus_IMAGE_STATUS_READY
}
