package nodecapacity

import (
	"context"
	"errors"
	"net/netip"
	"os"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func write(t *testing.T, path, content string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

func machine(t *testing.T) Reader {
	t.Helper()
	root := t.TempDir()
	r := Reader{Proc: filepath.Join(root, "proc"), Sys: filepath.Join(root, "sys"), Smi: func(context.Context, ...string) ([]byte, error) {
		return nil, errors.New("nvidia-smi: not found")
	}}
	write(t, filepath.Join(r.Sys, "devices/system/cpu/online"), "0-3,6,8-9\n")
	write(t, filepath.Join(r.Proc, "meminfo"), "MemTotal:       16303672 kB\nMemFree:         1000000 kB\n")
	return r
}

func TestAMachineWithNoGPU(t *testing.T) {
	got, err := machine(t).Read(context.Background(), t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	if got.CpuCount != 7 || got.MemoryBytes != 16303672*1024 || got.DiskBytes == 0 || got.Devices == nil || len(got.Devices) != 0 {
		t.Fatalf("capacity = %+v", got)
	}
}

func TestTheGPUsOfTheNVIDIADriverInOrderWithTheMemoryNvidiaSmiGives(t *testing.T) {
	r := machine(t)
	write(t, filepath.Join(r.Proc, "driver/nvidia/gpus/0000:01:00.0/information"), "Model: \t\t NVIDIA A100-SXM4-80GB\nIRQ:   \t\t 34\nGPU UUID: \t GPU-bbbb\n")
	write(t, filepath.Join(r.Proc, "driver/nvidia/gpus/0000:02:00.0/information"), "Model: \t\t NVIDIA A100-SXM4-80GB\nGPU UUID: \t GPU-aaaa\n")
	r.Smi = func(context.Context, ...string) ([]byte, error) {
		return []byte("GPU-aaaa, 81920\nGPU-bbbb, [N/A]\n"), nil
	}
	got, err := r.Read(context.Background(), t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	if len(got.Devices) != 2 || got.Devices[0].ID != "GPU-aaaa" || got.Devices[1].ID != "GPU-bbbb" || got.Devices[0].Model != "NVIDIA A100-SXM4-80GB" {
		t.Fatalf("devices = %+v", got.Devices)
	}
	if got.Devices[0].MemoryBytes != apigen.Some[uint64](81920<<20) || got.Devices[1].MemoryBytes.Present {
		t.Fatalf("the memory of the devices = %+v, %+v", got.Devices[0].MemoryBytes, got.Devices[1].MemoryBytes)
	}
	if check := (&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &apigen.Node{
		Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL, Operator: apigen.NodeOperator{Name: "w"},
		Reported: apigen.NodeReported{UnderlayAddress: apigen.AddrOf(netip.MustParseAddr("10.0.0.1")), Capacity: apigen.Some(got)},
	}}}).CheckValue(); !check.OK() {
		t.Fatalf("the capacity read breaks %+v", check)
	}
}

func TestAReadThatFails(t *testing.T) {
	for name, change := range map[string]func(r *Reader){
		"no CPU list":          func(r *Reader) { _ = os.Remove(filepath.Join(r.Sys, "devices/system/cpu/online")) },
		"a meminfo of no size": func(r *Reader) { write(t, filepath.Join(r.Proc, "meminfo"), "MemFree: 10 kB\n") },
		"a GPU with no UUID": func(r *Reader) {
			write(t, filepath.Join(r.Proc, "driver/nvidia/gpus/0000:01:00.0/information"), "Model: NVIDIA T4\n")
		},
	} {
		r := machine(t)
		change(&r)
		if _, err := r.Read(context.Background(), t.TempDir()); err == nil {
			t.Errorf("%s: the read did not fail", name)
		}
	}
	if _, err := machine(t).Read(context.Background(), filepath.Join(t.TempDir(), "absent")); err == nil {
		t.Error("a data directory that is not there was read")
	}
}

func TestCountCPUList(t *testing.T) {
	for list, want := range map[string]uint32{"0": 1, "0-7": 8, "0-3,5,7-8": 7} {
		if got, err := countCPUList(list); err != nil || got != want {
			t.Errorf("countCPUList(%q) = %d, %v, want %d", list, got, err, want)
		}
	}
	for _, list := range []string{"", "3-1", "a"} {
		if _, err := countCPUList(list); err == nil {
			t.Errorf("countCPUList(%q) did not fail", list)
		}
	}
}
