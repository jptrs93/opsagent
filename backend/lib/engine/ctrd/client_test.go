package ctrd

import (
	"testing"

	"github.com/containerd/containerd/v2/pkg/oci"
	"github.com/opencontainers/runtime-spec/specs-go"
)

func TestVersionAtLeast(t *testing.T) {
	cases := []struct {
		version string
		want    bool
	}{
		{"v2.3.5", true},
		{"2.3.0", true},
		{"v2.4.0-beta.0", true},
		{"v3.0.0", true},
		{"v2.2.8", false},
		{"v2.0.5", false},
		{"v1.7.35", false},
		{"", false},
		{"garbage", false},
		{"v2.3.5+unknown", true},
	}
	for _, tc := range cases {
		if got := versionAtLeast(tc.version, 2, 3); got != tc.want {
			t.Errorf("versionAtLeast(%q, 2, 3) = %v, want %v", tc.version, got, tc.want)
		}
	}
}

func TestProcessUserReadsTheResolvedIDs(t *testing.T) {
	uid, gid, err := processUser(&oci.Spec{Process: &specs.Process{User: specs.User{UID: 1000, GID: 2000, Username: "ignored"}}})
	if err != nil || uid != 1000 || gid != 2000 {
		t.Fatalf("processUser = %d:%d, %v, want 1000:2000", uid, gid, err)
	}
	if _, _, err := processUser(&oci.Spec{}); err == nil {
		t.Fatal("a spec with no process must be an error, not root")
	}
	if _, _, err := processUser(nil); err == nil {
		t.Fatal("a missing spec must be an error, not root")
	}
}
