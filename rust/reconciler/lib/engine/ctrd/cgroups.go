package ctrd

import (
	"bufio"
	"context"
	"fmt"
	"log/slog"
	"os"
	"path"
	"path/filepath"
	"strconv"
	"strings"
	"sync"

	"github.com/containerd/containerd/v2/core/containers"
	"github.com/containerd/containerd/v2/pkg/oci"
	"github.com/jptrs93/opsagent/rust/reconciler/ainit"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/noderesources"
	"github.com/opencontainers/runtime-spec/specs-go"
)

const bestEffortGroup = "best_effort"

// Cgroup is where a container stands in the cgroup tree of the node and what
// its group is given. A container that states no CPU stands under the
// best_effort group. MemoryBytes is the limit and the protection of the
// group, with no swap beyond it.
type Cgroup struct {
	BestEffort     bool
	CPUWeight      uint64
	CPULimitMillis uint32
	MemoryBytes    uint64
	OOMScoreAdj    int
}

func parentCgroup() string {
	return "/" + ainit.StaticConfig.CtrdNamespace
}

func (g Cgroup) path(id string) string {
	if g.BestEffort {
		return path.Join(parentCgroup(), bestEffortGroup, id)
	}
	return path.Join(parentCgroup(), id)
}

func withCgroup(g Cgroup, id string) oci.SpecOpts {
	return func(_ context.Context, _ oci.Client, _ *containers.Container, s *oci.Spec) error {
		s.Linux.CgroupsPath = g.path(id)
		adj := g.OOMScoreAdj
		s.Process.OOMScoreAdj = &adj
		if s.Linux.Resources == nil {
			s.Linux.Resources = &specs.LinuxResources{}
		}
		r := s.Linux.Resources
		if r.Unified == nil {
			r.Unified = map[string]string{}
		}
		r.Unified["cpu.weight"] = strconv.FormatUint(g.CPUWeight, 10)
		r.Unified["memory.oom.group"] = "1"
		if g.MemoryBytes > 0 {
			limit := int64(g.MemoryBytes)
			if r.Memory == nil {
				r.Memory = &specs.LinuxMemory{}
			}
			r.Memory.Limit, r.Memory.Swap = &limit, &limit
			r.Unified["memory.min"] = strconv.FormatUint(g.MemoryBytes, 10)
		}
		if g.CPULimitMillis > 0 {
			period := uint64(100000)
			quota := int64(g.CPULimitMillis) * 100
			if r.CPU == nil {
				r.CPU = &specs.LinuxCPU{}
			}
			r.CPU.Quota, r.CPU.Period = &quota, &period
		}
		return nil
	}
}

// cgroupTree is the two groups the containers of the node stand under: the
// parent, and best_effort inside it. The kernel protects the memory of a
// container only as far as every group above it is protected, so each of
// the two carries the sum of the memory its containers reserve.
type cgroupTree struct {
	mu   sync.Mutex
	root string
	// held is the reservations of the containers this process started, by
	// container id. A container is in it from before its group exists, so
	// the sum is raised before the container starts.
	held map[string]Cgroup
}

// Cgroups is the cgroup tree of this node.
var Cgroups = &cgroupTree{root: "/sys/fs/cgroup", held: map[string]Cgroup{}}

func (t *cgroupTree) parentDir() string {
	return filepath.Join(t.root, parentCgroup())
}

// Ensure makes the two groups with their CPU weights and writes the memory
// each protects, from the containers that already stand under it. The agent
// calls it at start.
func (t *cgroupTree) Ensure() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	parent := t.parentDir()
	bestEffort := filepath.Join(parent, bestEffortGroup)
	for _, group := range []struct {
		dir    string
		weight uint64
	}{{parent, noderesources.ParentCPUWeight}, {bestEffort, noderesources.BestEffortCPUWeight}} {
		if err := os.MkdirAll(group.dir, 0o755); err != nil {
			return err
		}
		if err := os.WriteFile(filepath.Join(filepath.Dir(group.dir), "cgroup.subtree_control"), []byte("+cpu +memory"), 0o644); err != nil {
			return fmt.Errorf("giving %s the cpu and memory controllers: %w", group.dir, err)
		}
		if err := os.WriteFile(filepath.Join(group.dir, "cpu.weight"), []byte(strconv.FormatUint(group.weight, 10)), 0o644); err != nil {
			return err
		}
	}
	return t.sync()
}

func (t *cgroupTree) reserve(id string, g Cgroup) {
	if g.MemoryBytes == 0 {
		return
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	t.held[id] = g
	if err := t.sync(); err != nil {
		slog.Error("writing the memory the container groups protect failed", "container", id, "err", err)
	}
}

func (t *cgroupTree) release(id string) {
	t.mu.Lock()
	defer t.mu.Unlock()
	delete(t.held, id)
	if err := t.sync(); err != nil {
		slog.Error("writing the memory the container groups protect failed", "container", id, "err", err)
	}
}

func (t *cgroupTree) sync() error {
	parent := t.parentDir()
	bestEffort := filepath.Join(parent, bestEffortGroup)
	direct, err := t.reserved(parent, false)
	if err != nil {
		return err
	}
	below, err := t.reserved(bestEffort, true)
	if err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(bestEffort, "memory.min"), []byte(strconv.FormatUint(below, 10)), 0o644); err != nil {
		return err
	}
	return os.WriteFile(filepath.Join(parent, "memory.min"), []byte(strconv.FormatUint(direct+below, 10)), 0o644)
}

// reserved is the memory the containers of a group reserve: what the group
// of each states, and what this process holds for a container whose group
// it has not made yet.
func (t *cgroupTree) reserved(dir string, bestEffort bool) (uint64, error) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return 0, err
	}
	var sum uint64
	for _, entry := range entries {
		if !entry.IsDir() || entry.Name() == bestEffortGroup {
			continue
		}
		if _, held := t.held[entry.Name()]; held {
			continue
		}
		b, err := os.ReadFile(filepath.Join(dir, entry.Name(), "memory.min"))
		if err != nil {
			continue
		}
		n, _ := strconv.ParseUint(strings.TrimSpace(string(b)), 10, 64)
		sum += n
	}
	for _, g := range t.held {
		if g.BestEffort == bestEffort {
			sum += g.MemoryBytes
		}
	}
	return sum, nil
}

// OOMKill is what the kernel's OOM killer did to a container.
type OOMKill int

const (
	NoOOMKill OOMKill = iota
	// OOMKillAtLimit is a kill because the container reached its own limit.
	OOMKillAtLimit
	// OOMKillForNode is a kill because the node ran out of memory.
	OOMKillForNode
)

// readOOMKill reads the memory.events of a container group. It is read
// before the task is deleted, which removes the group. The group counts in
// oom_kill each of its processes any OOM killer took, and in oom each time
// it reached its own limit.
func readOOMKill(cgroupsPath string) OOMKill {
	if cgroupsPath == "" {
		return NoOOMKill
	}
	f, err := os.Open(filepath.Join(Cgroups.root, cgroupsPath, "memory.events"))
	if err != nil {
		return NoOOMKill
	}
	defer f.Close()
	counts := map[string]uint64{}
	scanner := bufio.NewScanner(f)
	for scanner.Scan() {
		if fields := strings.Fields(scanner.Text()); len(fields) == 2 {
			counts[fields[0]], _ = strconv.ParseUint(fields[1], 10, 64)
		}
	}
	switch {
	case counts["oom_kill"] == 0:
		return NoOOMKill
	case counts["oom"] > 0:
		return OOMKillAtLimit
	}
	return OOMKillForNode
}
