package ctrd

import (
	"context"
	"maps"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/containerd/containerd/v2/pkg/oci"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/opencontainers/runtime-spec/specs-go"
)

func testTree(t *testing.T) (*cgroupTree, string) {
	t.Helper()
	ainit.StaticConfig.CtrdNamespace = "opendeploy"
	tree := &cgroupTree{root: t.TempDir(), held: map[string]Cgroup{}}
	if err := os.WriteFile(filepath.Join(tree.root, "cgroup.subtree_control"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	return tree, filepath.Join(tree.root, "opendeploy")
}

func fileOf(t *testing.T, path string) string {
	t.Helper()
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(b))
}

func containerGroup(t *testing.T, dir, memoryMin string) {
	t.Helper()
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "memory.min"), []byte(memoryMin+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestTheGroupsCarryTheirWeightsAndTheSumOfWhatTheirContainersReserve(t *testing.T) {
	tree, parent := testTree(t)
	// Containers a process before this one started.
	containerGroup(t, filepath.Join(parent, "reserving"), "1000")
	containerGroup(t, filepath.Join(parent, "plain"), "0")
	containerGroup(t, filepath.Join(parent, "best_effort", "memory-only"), "300")
	if err := tree.Ensure(); err != nil {
		t.Fatal(err)
	}
	want := func(file, value string) {
		t.Helper()
		if got := fileOf(t, filepath.Join(parent, file)); got != value {
			t.Fatalf("%s = %s, want %s", file, got, value)
		}
	}
	want("cpu.weight", "2000")
	want("best_effort/cpu.weight", "500")
	want("memory.min", "1300")
	want("best_effort/memory.min", "300")

	// The sum is raised before the group of the container exists.
	tree.reserve("new", Cgroup{MemoryBytes: 50})
	tree.reserve("new-best-effort", Cgroup{BestEffort: true, MemoryBytes: 7})
	tree.reserve("no-memory", Cgroup{BestEffort: true})
	want("memory.min", "1357")
	want("best_effort/memory.min", "307")
	// Once the group exists it is counted once.
	containerGroup(t, filepath.Join(parent, "new"), "50")
	tree.reserve("other", Cgroup{MemoryBytes: 1})
	want("memory.min", "1358")

	tree.release("new-best-effort")
	want("best_effort/memory.min", "300")
	if err := os.RemoveAll(filepath.Join(parent, "reserving")); err != nil {
		t.Fatal(err)
	}
	tree.release("reserving")
	want("memory.min", "351")
}

func TestTheOOMKillOfAContainerIsReadFromItsMemoryEvents(t *testing.T) {
	root := Cgroups.root
	Cgroups.root = t.TempDir()
	t.Cleanup(func() { Cgroups.root = root })
	cases := []struct {
		events string
		want   OOMKill
	}{
		{"low 0\nhigh 0\nmax 12\noom 0\noom_kill 0\noom_group_kill 0\n", NoOOMKill},
		{"low 0\nhigh 0\nmax 40\noom 1\noom_kill 3\noom_group_kill 1\n", OOMKillAtLimit},
		{"low 0\nhigh 0\nmax 0\noom 0\noom_kill 2\noom_group_kill 1\n", OOMKillForNode},
	}
	for _, c := range cases {
		dir := filepath.Join(Cgroups.root, "opendeploy", "c")
		if err := os.MkdirAll(dir, 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(dir, "memory.events"), []byte(c.events), 0o644); err != nil {
			t.Fatal(err)
		}
		if got := readOOMKill("/opendeploy/c"); got != c.want {
			t.Errorf("events %q: %v, want %v", c.events, got, c.want)
		}
	}
	if got := readOOMKill("/opendeploy/gone"); got != NoOOMKill {
		t.Errorf("a group that is gone: %v", got)
	}
}

func TestTheSpecOfAContainerStatesItsGroup(t *testing.T) {
	ainit.StaticConfig.CtrdNamespace = "opendeploy"
	s := &oci.Spec{Linux: &specs.Linux{}, Process: &specs.Process{}}
	g := Cgroup{BestEffort: true, CPUWeight: 100, CPULimitMillis: 1500, MemoryBytes: 1 << 30, OOMScoreAdj: 0}
	if err := withCgroup(g, "c1")(context.Background(), nil, nil, s); err != nil {
		t.Fatal(err)
	}
	r := s.Linux.Resources
	if s.Linux.CgroupsPath != "/opendeploy/best_effort/c1" || *s.Process.OOMScoreAdj != 0 ||
		*r.Memory.Limit != 1<<30 || *r.Memory.Swap != 1<<30 || *r.CPU.Quota != 150000 || *r.CPU.Period != 100000 {
		t.Fatalf("spec = path %s, resources %+v", s.Linux.CgroupsPath, r)
	}
	want := map[string]string{"cpu.weight": "100", "memory.oom.group": "1", "memory.min": "1073741824"}
	if !maps.Equal(r.Unified, want) {
		t.Fatalf("unified = %v, want %v", r.Unified, want)
	}

	s = &oci.Spec{Linux: &specs.Linux{}, Process: &specs.Process{}}
	if err := withCgroup(Cgroup{CPUWeight: 4700, OOMScoreAdj: 1000}, "c2")(context.Background(), nil, nil, s); err != nil {
		t.Fatal(err)
	}
	r = s.Linux.Resources
	if s.Linux.CgroupsPath != "/opendeploy/c2" || *s.Process.OOMScoreAdj != 1000 || r.Memory != nil || r.CPU != nil ||
		!maps.Equal(r.Unified, map[string]string{"cpu.weight": "4700", "memory.oom.group": "1"}) {
		t.Fatalf("spec = path %s, resources %+v", s.Linux.CgroupsPath, r)
	}
}
