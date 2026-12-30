package installer

import (
	"bytes"
	"context"
	"os"
	"path/filepath"

	"github.com/jptrs93/opsagent/rust/reconciler/lib/runtimebin"
)

func stageDep(dep runtimebin.Component, arch, tmp string) (runtimebin.Staged, error) {
	dir := filepath.Join(tmp, "runtime-"+dep.Name)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return runtimebin.Staged{}, runtimebin.Failed(runtimebin.InstallFailed, err)
	}
	return runtimebin.Fetch(context.Background(), dep, arch, dir, info)
}

// applyRuntime (phase 2) installs the staged runtime binaries into their version
// dirs, points the active symlinks in the runtime bin dir at them, renders
// config.toml, installs/enables the unit, and restarts containerd only when the
// active version or config.toml changed. No downloads.
func applyRuntime(deps []runtimebin.Staged) error {
	info("Provisioning bundled container runtime")

	changed := false
	for _, sd := range deps {
		ch, _, err := runtimebin.Install(sd)
		if err != nil {
			return err
		}
		changed = changed || ch
	}

	if err := ensureDir(containerdRoot, 0o700); err != nil {
		return runtimebin.Failed(runtimebin.InstallFailed, err)
	}
	if err := ensureDir(volumesDir, 0o700); err != nil {
		return runtimebin.Failed(runtimebin.InstallFailed, err)
	}

	config := []byte(renderContainerdConfig())
	if existing, err := os.ReadFile(runtimeConfig); err != nil || !bytes.Equal(existing, config) {
		changed = true
	}
	if err := writeFile(runtimeConfig, config, 0o644); err != nil {
		return runtimebin.Failed(runtimebin.InstallFailed, err)
	}

	if err := writeFile(containerdUnitPath, unitContainerd, 0o644); err != nil {
		return runtimebin.Failed(runtimebin.InstallFailed, err)
	}
	if err := systemctl("daemon-reload"); err != nil {
		return runtimebin.Failed(runtimebin.InstallFailed, err)
	}
	if err := systemctl("enable", containerdService); err != nil {
		return runtimebin.Failed(runtimebin.InstallFailed, err)
	}

	// Start if down; if already running and the active binaries or config.toml
	// changed, restart so they take effect (the running daemon holds the old
	// inode and read its config at start).
	switch {
	case !unitActive(containerdService):
		info("starting %s", containerdService)
		return startFailed(systemctl("start", containerdService))
	case changed:
		info("restarting %s (runtime binaries or config updated)", containerdService)
		return startFailed(systemctl("restart", containerdService))
	default:
		info("%s already current", containerdService)
		return nil
	}
}

func startFailed(err error) error {
	if err != nil {
		return runtimebin.Failed(runtimebin.StartFailed, err)
	}
	return nil
}
