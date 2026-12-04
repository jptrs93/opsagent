package primarybootstrap

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

func TestInitializeCreatesCompletePrimaryState(t *testing.T) {
	dir := t.TempDir()
	initial := systemconfig.DefaultInitial()
	initial.WebTLSSelfManaged = true
	service := Service{DataDir: dir}
	result, err := service.Initialize(context.Background(), Options{
		Initial: initial,
	})
	if err != nil {
		t.Fatalf("Initialize: %v", err)
	}
	if !strings.HasPrefix(result.EnrollmentFingerprint, "sha256:") {
		t.Fatalf("EnrollmentFingerprint = %q", result.EnrollmentFingerprint)
	}
	if err := service.Validate(context.Background()); err != nil {
		t.Fatalf("Validate: %v", err)
	}

	machineKeyPath := filepath.Join(dir, "machine.key")
	info, err := os.Stat(machineKeyPath)
	if err != nil {
		t.Fatalf("stat machine.key: %v", err)
	}
	if got := info.Mode().Perm(); got != 0o600 {
		t.Fatalf("machine.key mode = %o, want 600", got)
	}

	machineID, err := readMachineID(dir)
	if err != nil {
		t.Fatal(err)
	}
	store := state.Open(filepath.Join(dir, "primary.db"), machineID)
	defer store.Close()
	if _, err := systemconfig.NewService(store); err != nil {
		t.Fatalf("systemconfig.NewService: %v", err)
	}
	secretsMgr, err := secrets.Open(dir, store)
	if err != nil {
		t.Fatalf("secrets.Open: %v", err)
	}
	if err := secretsMgr.VerifyRootKey(result.RootKey); err != nil || !secretsMgr.RootKeyRotationDue() {
		t.Fatalf("the root key of a new cluster: verify %v, rotation due %v; want it to verify and be due a rotation", err, secretsMgr.RootKeyRotationDue())
	}
	clusterMaterial, err := pki.LoadPrimary(secretsMgr)
	if err != nil {
		t.Fatalf("pki.LoadPrimary: %v", err)
	}
	nodes := nodes.ListNodes(store.Queries())
	if len(nodes) != 1 || nodes[0].Name != "primary" {
		t.Fatalf("primary nodes = %+v, want one named primary", nodes)
	}
	if nodes[0].Identifier == "" || nodes[0].Identifier != machineID || nodes[0].ID != store.Self().ID {
		t.Fatalf("primary identifier = %q and id %d, want the generated value %q of machine.id and the node %d the engine writes as", nodes[0].Identifier, nodes[0].ID, machineID, store.Self().ID)
	}
	if len(nodes[0].Roles) != 1 || nodes[0].Roles[0] != apigen.NodeRole_NODE_ROLE_PRIMARY || nodes[0].WGPublicKey == "" {
		t.Fatalf("the node of the primary = %+v, want the primary role and a WireGuard key", nodes[0])
	}
	if got := certu.MustCertCommonNameFromPEM(clusterMaterial.PrimaryCert); got != nodes[0].Identifier {
		t.Fatalf("primary certificate CN = %q, want node identifier %q", got, nodes[0].Identifier)
	}
	caPEM, err := pki.LoadWebUILocalCA(secretsMgr)
	if err != nil || len(caPEM) == 0 {
		t.Fatalf("pki.LoadWebUILocalCA: %v (len %d)", err, len(caPEM))
	}
	if exported, err := os.ReadFile(certu.WebUILocalCAPath(dir)); err != nil || string(exported) != string(caPEM) {
		t.Fatalf("exported CA file: err=%v matches=%v", err, string(exported) == string(caPEM))
	}
}

func TestInitializeRejectsExistingDatabase(t *testing.T) {
	dir := t.TempDir()
	initial := systemconfig.DefaultInitial()
	service := Service{DataDir: dir}
	if _, err := service.Initialize(context.Background(), Options{Initial: initial}); err != nil {
		t.Fatalf("first Initialize: %v", err)
	}
	if _, err := service.Initialize(context.Background(), Options{Initial: initial}); err == nil || !strings.Contains(err.Error(), "already exists") {
		t.Fatalf("second Initialize error = %v, want already exists", err)
	}
}

// A cluster that v0.0.640 or an earlier release installed has no machine.id.
// The first read writes it from the node that has the primary role.
func TestMachineIDIsWrittenOnceForAClusterInstalledBeforeIt(t *testing.T) {
	dir := t.TempDir()
	if _, err := (Service{DataDir: dir}).Initialize(context.Background(), Options{Initial: systemconfig.DefaultInitial()}); err != nil {
		t.Fatalf("Initialize: %v", err)
	}
	installed, err := readMachineID(dir)
	if err != nil {
		t.Fatal(err)
	}
	if info, err := os.Stat(filepath.Join(dir, machineIDFile)); err != nil || info.Mode().Perm() != 0o600 {
		t.Fatalf("machine.id: %v, %v, want mode 600", info, err)
	}
	if err := os.Remove(filepath.Join(dir, machineIDFile)); err != nil {
		t.Fatal(err)
	}
	got, err := MachineID(dir)
	if err != nil || got != installed {
		t.Fatalf("MachineID with no file = %q, %v, want %q", got, err, installed)
	}
	if written, err := readMachineID(dir); err != nil || written != installed {
		t.Fatalf("machine.id after the read = %q, %v, want %q", written, err, installed)
	}
	if err := (Service{DataDir: dir}).Validate(context.Background()); err != nil {
		t.Fatalf("Validate: %v", err)
	}
}

// The machine key cannot be written here, so Initialize fails after it wrote
// machine.id and the database.
func TestAFailedInitializeLeavesNoMachineFiles(t *testing.T) {
	dir := t.TempDir()
	if err := os.Mkdir(filepath.Join(dir, "machine.key"), 0o700); err != nil {
		t.Fatal(err)
	}
	if _, err := (Service{DataDir: dir}).Initialize(context.Background(), Options{Initial: systemconfig.DefaultInitial()}); err == nil || !strings.Contains(err.Error(), "initializing secrets store") {
		t.Fatalf("Initialize with a machine key that cannot be written = %v, want the failure of the secrets store", err)
	}
	for _, name := range []string{"primary.db", "machine.key", machineIDFile} {
		if _, err := os.Stat(filepath.Join(dir, name)); !os.IsNotExist(err) {
			t.Fatalf("%s after a failed Initialize: %v, want no file", name, err)
		}
	}
}
