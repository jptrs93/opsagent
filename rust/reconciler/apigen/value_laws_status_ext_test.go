package apigen

import (
	"slices"
	"strings"
	"testing"
)

func TestNormalSoftwareVersion(t *testing.T) {
	for _, tc := range []struct{ raw, want string }{
		{"570.86.16", "570.86.16"},
		{"535.183.01", "535.183.01"},
		{"1.17.4", "1.17.4"},
		{"1.17.4-1", "1.17.4-1"},
		{"1.17.0-rc.1", "1.17.0-rc.1"},
		{"1.17.4~rc.1-1", "1.17.4~rc.1-1"},
		{"1:1.17.4-1", "1:1.17.4-1"},
		{":1.2", "1.2"},
		{"1.2/3", "1.23"},
		{"2.3.7", "2.3.7"},
		{"1.5.3+dev", "1.5.3+dev"},
		{"v0.0.666", "v0.0.666"},
		{"0.0.666-3-g01135b7b", "0.0.666-3-g01135b7b"},
		{" 570.86.16\n", "570.86.16"},
		{"-rc1", "rc1"},
		{"1.2 (build 7)", "1.2build7"},
		{"版本 1.2", "1.2"},
		{strings.Repeat("1.", 40), strings.Repeat("1.", 32)},
		{"", ""},
		{"~~ \n", ""},
		{"...", ""},
	} {
		got := NormalSoftwareVersion(tc.raw)
		if got != tc.want {
			t.Errorf("NormalSoftwareVersion(%q) = %q, want %q", tc.raw, got, tc.want)
		}
		if got != "" && !IsSoftwareVersion(got) {
			t.Errorf("NormalSoftwareVersion(%q) = %q, which is no version", tc.raw, got)
		}
		if IsSoftwareVersion(tc.raw) && got != tc.raw {
			t.Errorf("NormalSoftwareVersion changed the version %q to %q", tc.raw, got)
		}
	}
}

func TestNormalDeviceModel(t *testing.T) {
	long := "NVIDIA RTX 6000 Ada Generation with a name that a driver made far too long"
	for _, tc := range []struct{ raw, want string }{
		{"NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 4090"},
		{"Tesla T4", "Tesla T4"},
		{"NVIDIA A100-SXM4-80GB", "NVIDIA A100-SXM4-80GB"},
		{"NVIDIA H100 80GB HBM3", "NVIDIA H100 80GB HBM3"},
		{"  Quadro P2000 \t", "Quadro P2000"},
		{"GeForce® RTX™ 3080", "GeForce RTX 3080"},
		{"Tesla\x00T4\x1b[0m", "TeslaT4[0m"},
		{long, long[:64]},
		{strings.Repeat("x", 63) + " y", strings.Repeat("x", 63)},
		{"", ""},
		{" \t\n", ""},
		{"显卡", ""},
	} {
		got := NormalDeviceModel(tc.raw)
		if got != tc.want {
			t.Errorf("NormalDeviceModel(%q) = %q, want %q", tc.raw, got, tc.want)
		}
		if got != "" && !IsDeviceModel(got) {
			t.Errorf("NormalDeviceModel(%q) = %q, which is no model", tc.raw, got)
		}
		if IsDeviceModel(tc.raw) && got != tc.raw {
			t.Errorf("NormalDeviceModel changed the model %q to %q", tc.raw, got)
		}
	}
}

func TestTheFormOfAValueThatIsNeverAltered(t *testing.T) {
	for _, tc := range []struct {
		name  string
		is    func(string) bool
		valid []string
		not   []string
	}{
		{"software version", IsSoftwareVersion,
			[]string{"570.86.16", "1.17.4-1", "1.17.4~rc.1-1", "1:1.17.4-1", "v0.0.666", "2.3.7", "1.5.3+dev", strings.Repeat("1", 64)},
			[]string{"", ".1", ":1", "~1", "1 2", "1/2", "1.2\n", strings.Repeat("1", 65)}},
		{"device id", IsDeviceID,
			[]string{"GPU-8f6d3a52-9c1e-4b7a-a2d0-5e3c1b9f7a64", "MIG-GPU-8f6d3a52-9c1e-4b7a-a2d0-5e3c1b9f7a64", "0000:65:00.0", "0"},
			[]string{"", "-GPU", "GPU 1", "GPU/1", "nvidia.com/gpu=0", "GPU-1\n", strings.Repeat("a", 65)}},
		{"device model", IsDeviceModel,
			[]string{"NVIDIA GeForce RTX 4090", "T4", "x", "A (b) [c] ~"},
			[]string{"", " T4", "T4 ", "Tesla\tT4", "GeForce®", strings.Repeat("x", 65)}},
		{"image reference", IsImageReference,
			[]string{
				"docker.io/library/postgres:17.2",
				"ghcr.io/example/app@sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
				"registry.example.com:5000/team/app:v1.2.3",
				"opendeploy.local/nix-docker-build/12/9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08:latest",
				"opendeploy-net:v0.0.666",
				"a" + strings.Repeat("b", 511),
			},
			[]string{"", ":latest", "/app", "app latest", "app:latest\n", "app?tag", "a" + strings.Repeat("b", 512)}},
		{"account name", IsAccountName,
			[]string{"root", "ops", "_apt", "deploy-1", "systemd-network", strings.Repeat("a", 32)},
			[]string{"", "Ops", "1ops", "-ops", "ops root", "ops\nroot", "../x", "ALL", strings.Repeat("a", 33)}},
		{"ACME token", IsAcmeToken,
			[]string{"evaGxfADs6pSRb2LAv9IZf17Dt3juxGJ-PCt92wr-oA", "a", strings.Repeat("a", 256)},
			[]string{"", "a.b", "a b", "a/b", "a=", "a\n", strings.Repeat("a", 257)}},
		{"ACME key authorization", IsAcmeKeyAuthorization,
			[]string{"evaGxfADs6pSRb2LAv9IZf17Dt3juxGJ-PCt92wr-oA.9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqTI"},
			[]string{
				"",
				"evaGxfADs6pSRb2LAv9IZf17Dt3juxGJ-PCt92wr-oA",
				"evaGxfADs6pSRb2LAv9IZf17Dt3juxGJ-PCt92wr-oA.short",
				".9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqTI",
				"token.9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqTI.",
				"to ken.9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqTI",
				"token.9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqT=",
			}},
	} {
		for _, v := range tc.valid {
			if !tc.is(v) {
				t.Errorf("%q is refused as a %s", v, tc.name)
			}
		}
		for _, v := range tc.not {
			if tc.is(v) {
				t.Errorf("%q is taken as a %s", v, tc.name)
			}
		}
	}
}

func TestFirstCutsAListToItsMaximum(t *testing.T) {
	names := make([]string, 300)
	for i := range names {
		names[i] = "a" + string(rune('a'+i/26)) + string(rune('a'+i%26))
	}
	if got := First(names, MaxMissingAccounts); len(got) != 256 || !slices.Equal(got, names[:256]) {
		t.Fatalf("First kept %d of 300, want the first 256", len(got))
	}
	if got := First(names[:256], MaxMissingAccounts); len(got) != 256 {
		t.Fatalf("First cut a list at its maximum to %d", len(got))
	}
	if got := First([]string(nil), MaxDevices); got != nil {
		t.Fatalf("First made %v of no list", got)
	}
}
