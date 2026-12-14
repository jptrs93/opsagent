package installer

import (
	"os"
	"path/filepath"

	"github.com/jptrs93/opsagent/backend/lib/runtimebin"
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
		return err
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
