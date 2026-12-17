//go:build rustreplay

package state

import (
	"bufio"
	"bytes"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

func utc(st apigen.InstanceStatus) apigen.InstanceStatus {
	st.UpdatedAt.Value = st.UpdatedAt.Value.UTC()
	st.Runner.Value.LastRestartAt.Value = st.Runner.Value.LastRestartAt.Value.UTC()
	return st
}

// The Rust worker starts from the statuses this store holds of the instances
// of its node, and hands each to the reconciler as the JSON of a status. It
// needs cargo.
func TestTheRustWorkerImportsTheStatusesOfItsInstances(t *testing.T) {
	data := t.TempDir()
	store := Open(filepath.Join(data, "secondary.db"))
	store.SetNodeID(7)
	assigned := func(instance uint64) projection.StoredNode {
		return projection.StoredNode{Path: projection.Path{projection.BranchNodeExclusive, 7, projection.NodeAssigned, instance}, Leaf: []byte{1}}
	}
	store.WriteProjectionTree(&projection.Stored{Spine: []byte{1}, Full: true, Put: []projection.StoredNode{assigned(11), assigned(12)}})

	crashed := runningStatus(11)
	crashed.Runner.Value.Devices = []string{"GPU-0"}
	store.WriteStatus(runningStatus(11))
	store.WriteStatus(crashed)
	preparing := apigen.InstanceStatus{
		InstanceID: 12,
		UpdatedAt:  apigen.Some(time.Unix(1_700_000_000, 123_456_789)),
		Preparer:   apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_RESOLVING}),
	}
	store.WriteStatus(preparing)
	store.WriteStatus(runningStatus(13))
	want := map[uint64]apigen.InstanceStatus{}
	for _, id := range []uint64{11, 12} {
		st, ok := store.LatestStatus(id)
		if !ok {
			t.Fatalf("no status of instance %d", id)
		}
		want[id] = utc(st)
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(filepath.Join(data, "tls"), 0o700); err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"node.key", "node.crt", "ca.crt"} {
		if err := os.WriteFile(filepath.Join(data, "tls", name), []byte(name), 0o600); err != nil {
			t.Fatal(err)
		}
	}

	manifest, err := filepath.Abs("../../../../rust/Cargo.toml")
	if err != nil {
		t.Fatal(err)
	}
	cmd := exec.Command("cargo", "run", "--quiet", "--manifest-path", manifest, "-p", "worker_migration", "--example", "go-worker", "--", data)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		t.Fatalf("%v: %s", err, stderr.String())
	}
	versions := map[uint64]uint32{11: 2, 12: 1}
	lines := bufio.NewScanner(bytes.NewReader(out))
	for lines.Scan() {
		var row struct {
			Instance uint64
			Version  uint32
			Status   apigen.InstanceStatus
		}
		if err := json.Unmarshal(lines.Bytes(), &row); err != nil {
			t.Fatalf("%v: %s", err, lines.Text())
		}
		expected, ok := want[row.Instance]
		if !ok || row.Version != versions[row.Instance] || !reflect.DeepEqual(utc(row.Status), expected) {
			t.Fatalf("instance %d version %d:\n got %+v\nwant %+v", row.Instance, row.Version, utc(row.Status), expected)
		}
		delete(want, row.Instance)
	}
	if len(want) != 0 {
		t.Fatalf("not imported: %+v", want)
	}
	for file, content := range map[string]string{"key.pem": "node.key", "cert.pem": "node.crt", "ca.pem": "ca.crt", "node.id": "7"} {
		got, err := os.ReadFile(filepath.Join(data, "member", file))
		if err != nil || string(got) != content {
			t.Fatalf("member/%s holds %q: %v", file, got, err)
		}
	}
}
