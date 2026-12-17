package installer

import (
	_ "embed"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
)

const (
	volumesDir         = "/var/lib/opendeploy-volumes"
	runtimeConfig      = "/var/lib/opendeploy/runtime/config.toml"
	containerdRoot     = "/var/lib/opendeploy-containerd"
	containerdSocket   = "/run/opendeploy/containerd.sock"
	containerdState    = "/run/opendeploy-containerd"
	containerdService  = "opendeploy-containerd.service"
	containerdUnitPath = "/etc/systemd/system/opendeploy-containerd.service"
)

//go:embed assets/opendeploy-containerd.service
var unitContainerd []byte

func renderContainerdConfig() string {
	return "version = 3\n" +
		"root = \"" + containerdRoot + "\"\n" +
		"state = \"" + containerdState + "\"\n\n" +
		"[grpc]\n" +
		"  address = \"" + containerdSocket + "\"\n"
}

func info(format string, args ...any) { fmt.Printf(format+"\n", args...) }

func ensureDir(dir string, mode os.FileMode) error {
	if err := os.MkdirAll(dir, mode); err != nil {
		return err
	}
	return os.Chmod(dir, mode)
}

func writeFile(path string, data []byte, mode os.FileMode) error {
	if err := os.MkdirAll(filepath.Dir(path), 0755); err != nil {
		return err
	}
	if err := os.WriteFile(path, data, mode); err != nil {
		return err
	}
	return os.Chmod(path, mode)
}

func systemctl(args ...string) error {
	cmd := exec.Command("systemctl", args...)
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	return cmd.Run()
}

func unitActive(unit string) bool {
	return exec.Command("systemctl", "is-active", "--quiet", unit).Run() == nil
}
