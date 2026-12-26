package nodecapacity

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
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
	return Reader{Proc: filepath.Join(root, "proc"), Sys: filepath.Join(root, "sys"), Smi: func(context.Context, ...string) ([]byte, error) {
		return nil, errors.New("nvidia-smi: not found")
	}}
}

func gpu(t *testing.T, r Reader, slot, model, id string) {
	t.Helper()
	write(t, filepath.Join(r.Proc, "driver/nvidia/gpus", slot, "information"), fmt.Sprintf("Model: \t\t %s\nIRQ:   \t\t 34\nGPU UUID: \t %s\n", model, id))
}

func TestTheModelOfADeviceIsStatedInItsForm(t *testing.T) {
	long := "NVIDIA RTX 6000 Ada Generation with a name that a driver made far too long"
	for _, tc := range []struct{ raw, want string }{
		{"NVIDIA A100-SXM4-80GB", "NVIDIA A100-SXM4-80GB"},
		{"NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 4090"},
		{"Tesla T4", "Tesla T4"},
		{"GeForce® RTX™ 3080", "GeForce RTX 3080"},
		{long, long[:64]},
	} {
		r := machine(t)
		gpu(t, r, "0000:01:00.0", tc.raw, "GPU-8f6d3a52-9c1e-4b7a-a2d0-5e3c1b9f7a64")
		devices, err := r.Devices(context.Background())
		if err != nil || len(devices) != 1 || devices[0].Model != tc.want || !apigen.IsDeviceModel(devices[0].Model) || !apigen.IsDeviceID(devices[0].ID) {
			t.Errorf("the devices of the model %q are %+v (%v), want the model %q", tc.raw, devices, err, tc.want)
		}
	}
	r := machine(t)
	gpu(t, r, "0000:01:00.0", "显卡", "GPU-aaaa")
	if devices, err := r.Devices(context.Background()); err == nil {
		t.Fatalf("a model with no character of the form gave the devices %+v, want the error of a GPU with no model", devices)
	}
}

func TestADeviceWhoseUUIDIsNoDeviceIDIsLeftOut(t *testing.T) {
	r := machine(t)
	gpu(t, r, "0000:01:00.0", "Tesla T4", "GPU-0001")
	gpu(t, r, "0000:02:00.0", "Tesla T4", "GPU/0002")
	gpu(t, r, "0000:03:00.0", "Tesla T4", "GPU-"+strings.Repeat("3", 64))
	for range 2 {
		devices, err := r.Devices(context.Background())
		if err != nil || len(devices) != 1 || devices[0].ID != "GPU-0001" {
			t.Fatalf("the devices are %+v (%v), want GPU-0001 alone", devices, err)
		}
	}
}

func TestTheDevicesAreInOrderOnceEachAndAtMostTheMaximum(t *testing.T) {
	r := machine(t)
	for i := range 70 {
		gpu(t, r, fmt.Sprintf("0000:%02x:00.0", i), "Tesla T4", fmt.Sprintf("GPU-%04d", 69-i))
	}
	gpu(t, r, "0000:ff:00.0", "Tesla T4", "GPU-0003")
	devices, err := r.Devices(context.Background())
	if err != nil || len(devices) != apigen.MaxDevices {
		t.Fatalf("%d devices (%v), want %d", len(devices), err, apigen.MaxDevices)
	}
	for i, d := range devices {
		if d.ID != fmt.Sprintf("GPU-%04d", i) {
			t.Fatalf("device %d is %s, want the first %d in order, each once", i, d.ID, apigen.MaxDevices)
		}
	}
}

func TestTheNvidiaSoftwareOfAMachine(t *testing.T) {
	missing := func(context.Context, ...string) ([]byte, error) { return nil, errors.New("nvidia-ctk: not found") }
	if driver, toolkit := (Reader{Sys: t.TempDir(), Ctk: missing}).NvidiaSoftware(context.Background()); driver != "" || toolkit != "" {
		t.Fatalf("a machine with neither stated driver %q and toolkit %q", driver, toolkit)
	}
	commit := "\ncommit: 9b69590c7428470a72f2ae05f826412976af1395\n"
	for _, tc := range []struct{ module, ctk, driver, toolkit string }{
		{"570.86.16\n", "NVIDIA Container Toolkit CLI version 1.17.4" + commit, "570.86.16", "1.17.4"},
		{"535.183.01\n", "NVIDIA Container Toolkit CLI version 1.20.1" + commit, "535.183.01", "1.20.1"},
		{"470.256.02\n", "NVIDIA Container Toolkit CLI version 1.17.0-rc.1" + commit, "470.256.02", "1.17.0-rc.1"},
		{"570.86.16\n", "NVIDIA Container Toolkit CLI version 1.17.4-1" + commit, "570.86.16", "1.17.4-1"},
		{"570.86.16\n", "NVIDIA Container Toolkit CLI version 1.17.4~rc.1-1" + commit, "570.86.16", "1.17.4~rc.1-1"},
		{"570.86.16\n", "NVIDIA Container Toolkit CLI version 1:1.17.4-1" + commit, "570.86.16", "1:1.17.4-1"},
		{"\n", "\n", "", ""},
		{strings.Repeat("9", 80), "version " + strings.Repeat("1.", 60), strings.Repeat("9", 64), strings.Repeat("1.", 32)},
	} {
		sys := t.TempDir()
		write(t, filepath.Join(sys, "module/nvidia/version"), tc.module)
		var asked []string
		ctk := func(_ context.Context, args ...string) ([]byte, error) {
			asked = args
			return []byte(tc.ctk), nil
		}
		driver, toolkit := (Reader{Sys: sys, Ctk: ctk}).NvidiaSoftware(context.Background())
		if driver != tc.driver || toolkit != tc.toolkit || len(asked) != 1 || asked[0] != "--version" {
			t.Errorf("of %q and %q: driver %q, toolkit %q, asked %v, want %q and %q", tc.module, tc.ctk, driver, toolkit, asked, tc.driver, tc.toolkit)
		}
		for _, v := range []string{driver, toolkit} {
			if v != "" && !apigen.IsSoftwareVersion(v) {
				t.Errorf("of %q and %q: %q is stated and is no version", tc.module, tc.ctk, v)
			}
		}
	}
}
