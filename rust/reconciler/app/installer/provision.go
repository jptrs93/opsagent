package installer

import (
	"context"
	"os"
	"path/filepath"
	"runtime"

	"github.com/jptrs93/opsagent/rust/reconciler/lib/runtimebin"
)

// ProvisionRuntime installs the worker's pinned dependencies without
// installing a Go primary or managing its data directory.
func ProvisionRuntime() error {
	arch, err := runtimebin.HostArch()
	if err != nil {
		return err
	}
	tmp, err := os.MkdirTemp("", "opendeploy-runtime-")
	if err != nil {
		return runtimebin.Failed(runtimebin.InstallFailed, err)
	}
	defer os.RemoveAll(tmp)
	var deps []runtimebin.Staged
	cache := os.Getenv("OPENDEPLOY_RUNTIME_DIR")
	for _, dep := range runtimebin.Components() {
		var staged runtimebin.Staged
		if cache != "" {
			file := filepath.Join(cache, filepath.Base(dep.URL(arch)))
			staged, err = runtimebin.Stage(dep, arch, tmp, file, info)
		} else {
			staged, err = stageDep(dep, arch, tmp)
		}
		if err != nil {
			return err
		}
		deps = append(deps, staged)
	}
	return applyRuntime(deps)
}

// ReconcileRuntime gives the machine the container runtime of this release.
// It installs the runtime a machine lacks, brings a runtime it holds to the
// pinned versions and starts containerd.
func ReconcileRuntime(ctx context.Context) error {
	if runtime.GOOS != "linux" {
		return nil
	}
	if _, err := os.Stat(containerdUnitPath); err != nil {
		return ProvisionRuntime()
	}
	for _, c := range runtimebin.Components() {
		if runtimebin.InstalledVersion(c) == "" {
			return ProvisionRuntime()
		}
	}
	runtimebin.ReconcileAtStartup(ctx)
	if !unitActive(containerdService) {
		return startFailed(systemctl("start", containerdService))
	}
	return nil
}
