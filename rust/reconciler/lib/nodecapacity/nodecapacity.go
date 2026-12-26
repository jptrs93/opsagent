// Package nodecapacity reads what a machine has: its architecture, its
// logical CPUs, its memory, the size of the filesystem of its data directory
// and its NVIDIA GPUs. The installer and the reconciler read through it.
package nodecapacity

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// Architecture is the architecture of the machine, which is the one the
// release binary was built for.
func Architecture() (apigen.CpuArchitecture, error) {
	switch runtime.GOARCH {
	case "amd64":
		return apigen.CpuArchitecture_CPU_ARCHITECTURE_AMD64, nil
	case "arm64":
		return apigen.CpuArchitecture_CPU_ARCHITECTURE_ARM64, nil
	}
	return 0, fmt.Errorf("unsupported architecture %s (need amd64 or arm64)", runtime.GOARCH)
}

// Reader reads the capacity under the given roots. Smi runs nvidia-smi with
// the arguments and returns its output, and Ctk does so for nvidia-ctk.
type Reader struct {
	Proc string
	Sys  string
	Smi  func(ctx context.Context, args ...string) ([]byte, error)
	Ctk  func(ctx context.Context, args ...string) ([]byte, error)
}

var loggedDeviceIDs sync.Map

// Host reads the capacity of this machine.
var Host = Reader{Proc: "/proc", Sys: "/sys", Smi: runTool("nvidia-smi"), Ctk: runTool("nvidia-ctk")}

// Read reads the capacity of the machine whose data directory is dataDir,
// with the devices in the order a node states them. A machine with no
// NVIDIA driver has no devices. The memory of a GPU is absent when
// nvidia-smi does not give it.
func (r Reader) Read(ctx context.Context, dataDir string) (apigen.NodeCapacity, error) {
	cpus, err := r.cpuCount()
	if err != nil {
		return apigen.NodeCapacity{}, fmt.Errorf("reading the CPUs online: %w", err)
	}
	memory, err := r.memoryBytes()
	if err != nil {
		return apigen.NodeCapacity{}, fmt.Errorf("reading the memory: %w", err)
	}
	disk, err := diskBytes(dataDir)
	if err != nil {
		return apigen.NodeCapacity{}, fmt.Errorf("reading the size of the filesystem of %s: %w", dataDir, err)
	}
	devices, err := r.nvidiaGPUs(ctx)
	if err != nil {
		return apigen.NodeCapacity{}, fmt.Errorf("reading the NVIDIA GPUs: %w", err)
	}
	return apigen.NodeCapacity{CpuCount: cpus, MemoryBytes: memory, DiskBytes: disk, Devices: devices}, nil
}

// UnifiedCgroups fails on a machine whose cgroup tree is not cgroup v2 alone.
func (r Reader) UnifiedCgroups() error {
	root := filepath.Join(r.Sys, "fs", "cgroup")
	if _, err := os.Stat(filepath.Join(root, "cgroup.controllers")); err != nil {
		return fmt.Errorf("this machine does not use cgroup v2: %s is not a unified cgroup tree. OpenDeploy needs cgroup v2 to run containers; boot the machine with systemd.unified_cgroup_hierarchy=1, or use a distribution that defaults to it", root)
	}
	return nil
}

func (r Reader) cpuCount() (uint32, error) {
	b, err := os.ReadFile(filepath.Join(r.Sys, "devices/system/cpu/online"))
	if err != nil {
		return 0, err
	}
	return countCPUList(strings.TrimSpace(string(b)))
}

// countCPUList counts a CPU list of the kernel, such as 0-3,5,7-8.
func countCPUList(list string) (uint32, error) {
	var n uint32
	for _, part := range strings.Split(list, ",") {
		first, last, isRange := strings.Cut(part, "-")
		lo, err := strconv.ParseUint(first, 10, 32)
		if err != nil {
			return 0, fmt.Errorf("CPU list %q: %w", list, err)
		}
		hi := lo
		if isRange {
			if hi, err = strconv.ParseUint(last, 10, 32); err != nil || hi < lo {
				return 0, fmt.Errorf("CPU list %q has the range %q", list, part)
			}
		}
		n += uint32(hi - lo + 1)
	}
	if n == 0 {
		return 0, fmt.Errorf("CPU list %q is empty", list)
	}
	return n, nil
}

func (r Reader) memoryBytes() (uint64, error) {
	b, err := os.ReadFile(filepath.Join(r.Proc, "meminfo"))
	if err != nil {
		return 0, err
	}
	for line := range strings.SplitSeq(string(b), "\n") {
		rest, ok := strings.CutPrefix(line, "MemTotal:")
		if !ok {
			continue
		}
		kb, err := strconv.ParseUint(strings.TrimSuffix(strings.TrimSpace(rest), " kB"), 10, 64)
		if err != nil || kb == 0 {
			return 0, fmt.Errorf("MemTotal %q", strings.TrimSpace(rest))
		}
		return kb * 1024, nil
	}
	return 0, fmt.Errorf("meminfo has no MemTotal")
}

func diskBytes(dir string) (uint64, error) {
	var st syscall.Statfs_t
	if err := syscall.Statfs(dir, &st); err != nil {
		return 0, err
	}
	size := uint64(st.Blocks) * uint64(st.Bsize)
	if size == 0 {
		return 0, fmt.Errorf("the filesystem has no blocks")
	}
	return size, nil
}

// NvidiaSoftware reads the version of the NVIDIA kernel driver the machine
// has loaded and of the NVIDIA Container Toolkit it has installed. Each is
// empty on a machine without it.
func (r Reader) NvidiaSoftware(ctx context.Context) (driver, toolkit string) {
	if b, err := os.ReadFile(filepath.Join(r.Sys, "module/nvidia/version")); err == nil {
		driver = apigen.NormalSoftwareVersion(string(b))
	}
	if out, err := r.Ctk(ctx, "--version"); err == nil {
		line, _, _ := strings.Cut(string(out), "\n")
		if fields := strings.Fields(line); len(fields) > 0 {
			toolkit = apigen.NormalSoftwareVersion(fields[len(fields)-1])
		}
	}
	return driver, toolkit
}

// Devices reads the devices of the machine, in the order a node states them.
func (r Reader) Devices(ctx context.Context) ([]apigen.NodeDevice, error) {
	return r.nvidiaGPUs(ctx)
}

// nvidiaGPUs lists the GPUs the NVIDIA kernel driver holds, with the model
// and the UUID it gives each, and the memory nvidia-smi gives.
func (r Reader) nvidiaGPUs(ctx context.Context) ([]apigen.NodeDevice, error) {
	dirs, err := os.ReadDir(filepath.Join(r.Proc, "driver/nvidia/gpus"))
	if errors.Is(err, os.ErrNotExist) {
		return []apigen.NodeDevice{}, nil
	}
	if err != nil {
		return nil, err
	}
	devices := make([]apigen.NodeDevice, 0, len(dirs))
	for _, dir := range dirs {
		b, err := os.ReadFile(filepath.Join(r.Proc, "driver/nvidia/gpus", dir.Name(), "information"))
		if err != nil {
			return nil, err
		}
		fields := driverFields(b)
		id, model := fields["GPU UUID"], apigen.NormalDeviceModel(fields["Model"])
		if id == "" || model == "" {
			return nil, fmt.Errorf("the GPU at %s has no UUID or no model", dir.Name())
		}
		if !apigen.IsDeviceID(id) {
			if _, logged := loggedDeviceIDs.LoadOrStore(id, struct{}{}); !logged {
				slog.WarnContext(ctx, fmt.Sprintf("the UUID of the GPU at %s is outside the form of a device id; the node does not state the GPU uuid=%q", dir.Name(), id))
			}
			continue
		}
		devices = append(devices, apigen.NodeDevice{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, ID: id, Model: model})
	}
	if len(devices) > 0 {
		memory := r.smiMemory(ctx)
		for i := range devices {
			if mb, ok := memory[devices[i].ID]; ok {
				devices[i].MemoryBytes = apigen.Some(mb)
			}
		}
	}
	apigen.SortDevices(devices)
	devices = slices.CompactFunc(devices, func(a, b apigen.NodeDevice) bool { return a.Kind == b.Kind && a.ID == b.ID })
	return apigen.First(devices, apigen.MaxDevices), nil
}

func driverFields(b []byte) map[string]string {
	fields := map[string]string{}
	scanner := bufio.NewScanner(bytes.NewReader(b))
	for scanner.Scan() {
		key, value, ok := strings.Cut(scanner.Text(), ":")
		if ok {
			fields[strings.TrimSpace(key)] = strings.TrimSpace(value)
		}
	}
	return fields
}

// smiMemory is the memory of each GPU by its UUID, as nvidia-smi gives it.
// It is empty when nvidia-smi is not there or fails.
func (r Reader) smiMemory(ctx context.Context) map[string]uint64 {
	out, err := r.Smi(ctx, "--query-gpu=uuid,memory.total", "--format=csv,noheader,nounits")
	memory := map[string]uint64{}
	if err != nil {
		return memory
	}
	for line := range strings.SplitSeq(string(out), "\n") {
		id, mib, ok := strings.Cut(line, ",")
		if !ok {
			continue
		}
		n, err := strconv.ParseUint(strings.TrimSpace(mib), 10, 64)
		if err == nil && n > 0 {
			memory[strings.TrimSpace(id)] = n << 20
		}
	}
	return memory
}

func runTool(name string) func(ctx context.Context, args ...string) ([]byte, error) {
	return func(ctx context.Context, args ...string) ([]byte, error) {
		ctx, cancel := context.WithTimeout(ctx, 20*time.Second)
		defer cancel()
		return exec.CommandContext(ctx, name, args...).Output()
	}
}
