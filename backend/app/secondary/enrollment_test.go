package secondary

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"encoding/pem"
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

func TestEnrollmentHTTPClientAcceptsPinnedCertificate(t *testing.T) {
	cert := enrollmentTestCertificate(t)
	fingerprint := certu.CertificateSPKISHA256(cert)
	client, err := enrollmentHTTPClient(fingerprint)
	if err != nil {
		t.Fatalf("enrollmentHTTPClient: %v", err)
	}
	verify := client.Transport.(*http.Transport).TLSClientConfig.VerifyConnection
	if err := verify(tls.ConnectionState{PeerCertificates: []*x509.Certificate{cert}}); err != nil {
		t.Fatalf("VerifyConnection: %v", err)
	}
}

func TestEnrollmentHTTPClientRejectsMismatchedCertificate(t *testing.T) {
	cert := enrollmentTestCertificate(t)
	wrong := sha256.Sum256([]byte("wrong"))
	client, err := enrollmentHTTPClient(certu.FormatSHA256Fingerprint(wrong[:]))
	if err != nil {
		t.Fatalf("enrollmentHTTPClient: %v", err)
	}
	verify := client.Transport.(*http.Transport).TLSClientConfig.VerifyConnection
	if err := verify(tls.ConnectionState{PeerCertificates: []*x509.Certificate{cert}}); err == nil {
		t.Fatal("VerifyConnection succeeded with mismatched fingerprint")
	}
}

func TestEnrollmentHTTPClientRequiresFingerprint(t *testing.T) {
	if _, err := enrollmentHTTPClient(""); err == nil {
		t.Fatal("enrollmentHTTPClient succeeded without fingerprint")
	}
}

func TestEnrollReturnsWhenContextCanceled(t *testing.T) {
	dataDir := t.TempDir()
	cert := enrollmentTestCertificate(t)
	ctx, cancel := context.WithCancel(context.Background())
	cancel()

	start := time.Now()
	err := Enroll(ctx, EnrollmentConfig{
		PrimaryEnrollmentAddr:        "127.0.0.1:1",
		PrimaryEnrollmentFingerprint: certu.CertificateSPKISHA256(cert),
		DataDir:                      dataDir,
		ClusterKeyPath:               filepath.Join(dataDir, "tls", "node.key"),
	})
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("Enroll error = %v, want context.Canceled", err)
	}
	if elapsed := time.Since(start); elapsed > 500*time.Millisecond {
		t.Fatalf("Enroll took %s after context cancellation", elapsed)
	}
}

func TestCacheEnrollmentBootstrapStateRejectsATreeItCannotStartFrom(t *testing.T) {
	accepted, _ := enrollmentAcceptedWithBootstrap(t, "secondary-1", func(f *treeFixture) {
		f.tree.Put(projection.Path{projection.BranchCluster}, []byte{1, 2, 3})
	})
	if err := cacheEnrollmentBootstrapState(EnrollmentConfig{DataDir: t.TempDir()}, accepted); err == nil {
		t.Fatal("cacheEnrollmentBootstrapState succeeded with a tree that holds no cluster prefix")
	}
	accepted, _ = enrollmentAcceptedWithBootstrap(t, "secondary-1", nil)
	accepted.NodeID = 0
	if err := cacheEnrollmentBootstrapState(EnrollmentConfig{DataDir: t.TempDir()}, accepted); err == nil {
		t.Fatal("cacheEnrollmentBootstrapState succeeded without a node id")
	}
	accepted, _ = enrollmentAcceptedWithBootstrap(t, "secondary-1", nil)
	accepted.NodeSnapshot.Tree.Value.Root[0] ^= 1
	if err := cacheEnrollmentBootstrapState(EnrollmentConfig{DataDir: t.TempDir()}, accepted); err == nil {
		t.Fatal("cacheEnrollmentBootstrapState succeeded with a tree that does not hash to its root")
	}
}

func TestMustLoadRuntimeConfigLoadsCachedBootstrapState(t *testing.T) {
	dataDir := t.TempDir()
	accepted, wantPrefix := enrollmentAcceptedWithBootstrap(t, "secondary-1", nil)

	if err := cacheEnrollmentBootstrapState(EnrollmentConfig{DataDir: dataDir}, accepted); err != nil {
		t.Fatalf("cacheEnrollmentBootstrapState: %v", err)
	}
	caPath, certPath, keyPath := writeRuntimeTLS(t, dataDir, "secondary-1")
	cfg := MustLoadRuntimeConfig(ainit.StaticConfiguration{
		DataDir:            dataDir,
		GitCacheDir:        filepath.Join(dataDir, "git-cache"),
		ReleasesDir:        dataDir + "-releases",
		NetproxyStatePath:  filepath.Join(dataDir, "netproxy", "netstate.pb"),
		PrimaryClusterAddr: "primary:9443",
	}, caPath, certPath, keyPath)

	if cfg.TLS == nil || cfg.NodeIdentifier != "secondary-1" || cfg.NodeID != 2 || cfg.ClusterPrefix != wantPrefix || cfg.NetDeploymentID != 11 {
		t.Fatalf("runtime config = %+v", cfg)
	}
}

func TestCacheEnrollmentBootstrapStateStoresTheTreeTheNodeStartsFrom(t *testing.T) {
	dataDir := t.TempDir()
	accepted, wantPrefix := enrollmentAcceptedWithBootstrap(t, "secondary-1", nil)
	if err := cacheEnrollmentBootstrapState(EnrollmentConfig{DataDir: dataDir}, accepted); err != nil {
		t.Fatal(err)
	}
	store := state.Open(filepath.Join(dataDir, "secondary.db"))
	defer store.Close()
	stored, ok, err := store.StoredProjectionTree(2)
	if err != nil || !ok || stored.BlockSeq != accepted.NodeSnapshot.BlockSeq || !bytes.Equal(rootOf(stored), accepted.NodeSnapshot.Tree.Value.Root) {
		t.Fatalf("stored tree: ok=%v err=%v", ok, err)
	}
	net, err := projection.ReadNet(stored.Tree, 2, stored.Scope, stored.BlockSeq)
	if err != nil {
		t.Fatalf("the network of the stored tree: %v", err)
	}
	if net.BlockSeq != accepted.NodeSnapshot.BlockSeq || net.Remote.Topology.LocalNodeID != 2 || net.Prefix != wantPrefix {
		t.Fatalf("the network of the stored tree = %+v", net)
	}
	if got := instanceIDs(store.FetchScheduledSnapshot(nil)); len(got) != 2 {
		t.Fatalf("instances stored by the enrollment = %v, want the two system instances", got)
	}
}

func rootOf(received *projection.Received) []byte {
	root := received.Tree.Root()
	return root[:]
}

func TestMustLoadRuntimeConfigRequiresCachedBootstrapState(t *testing.T) {
	dataDir := t.TempDir()
	caPath, certPath, keyPath := writeRuntimeTLS(t, dataDir, "secondary-1")
	defer func() {
		if recover() == nil {
			t.Fatal("MustLoadRuntimeConfig did not panic without cached bootstrap state")
		}
	}()
	MustLoadRuntimeConfig(ainit.StaticConfiguration{DataDir: dataDir}, caPath, certPath, keyPath)
}

func enrollmentAcceptedWithBootstrap(t *testing.T, machine string, mutate func(*treeFixture)) (*apigen.EnrollmentAccepted, network.Prefix) {
	t.Helper()
	const nodeID uint64 = 2
	prefix := network.GeneratePrefix()
	f := newTreeFixture(t, nodeID, prefix)
	f.self.UnderlayAddress = "192.0.2.2"
	f.setSelf()
	system := func(id, deploymentID uint64, name string, spec *apigen.DeploymentSpec) apigen.NodeInstance {
		return apigen.NodeInstance{
			Instance: apigen.Instance{
				ID:         id,
				NodeID:     nodeID,
				Deployment: apigen.DeploymentRef{DeploymentID: deploymentID, Version: 1},
				State:      apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING,
			},
			Config: apigen.DeploymentRecord{
				Deployment: apigen.Deployment{ID: deploymentID, Scheduling: apigen.DedicatedScheduling(true, nodeID), Spec: *spec, SpaceID: internaldeploy.SpaceID, Name: name},
				Metadata:   apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 1}},
			},
		}
	}
	f.assign(system(1, 10, internaldeploy.SelfName, internaldeploy.SelfSpec()))
	f.assign(system(2, 11, internaldeploy.NetproxyName, internaldeploy.NetproxySpec()))
	f.setLive(10, 11)
	if mutate != nil {
		mutate(f)
	}
	f.blockSeq = 2
	return &apigen.EnrollmentAccepted{ID: 1, NodeID: nodeID, NodeName: machine, NodeSnapshot: *f.snapshot()}, prefix
}

func writeRuntimeTLS(t *testing.T, dataDir, machine string) (string, string, string) {
	t.Helper()
	caCert, caKey, err := certu.GenerateClusterCA("test-ca")
	if err != nil {
		t.Fatalf("GenerateClusterCA: %v", err)
	}
	cert, key, err := certu.GenerateNodeCertificate(caCert, caKey, machine)
	if err != nil {
		t.Fatalf("GenerateNodeCertificate: %v", err)
	}
	caPath, certPath, keyPath := certu.SecondaryTLSPaths(filepath.Join(dataDir, "tls"))
	if err := os.MkdirAll(filepath.Dir(caPath), 0o750); err != nil {
		t.Fatalf("MkdirAll: %v", err)
	}
	for path, contents := range map[string][]byte{caPath: caCert, certPath: cert, keyPath: key} {
		if err := os.WriteFile(path, contents, 0o600); err != nil {
			t.Fatalf("WriteFile(%s): %v", path, err)
		}
	}
	return caPath, certPath, keyPath
}

func enrollmentTestCertificate(t *testing.T) *x509.Certificate {
	t.Helper()
	caCert, caKey, err := certu.GenerateClusterCA("test-ca")
	if err != nil {
		t.Fatalf("GenerateClusterCA: %v", err)
	}
	certPEM, _, err := certu.GenerateNodeCertificate(caCert, caKey, "primary")
	if err != nil {
		t.Fatalf("GenerateNodeCertificate: %v", err)
	}
	block, _ := pem.Decode(certPEM)
	if block == nil {
		t.Fatal("certificate PEM did not decode")
	}
	cert, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		t.Fatalf("ParseCertificate: %v", err)
	}
	return cert
}

func TestLoadOrGenerateClusterKeyIsStable(t *testing.T) {
	path := filepath.Join(t.TempDir(), "tls", "node.key")
	first, err := loadOrGenerateClusterKey(path)
	if err != nil {
		t.Fatal(err)
	}
	info, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode().Perm() != 0o600 {
		t.Fatalf("cluster key mode = %v, want 0600", info.Mode().Perm())
	}
	second, err := loadOrGenerateClusterKey(path)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(first, second) {
		t.Fatal("cluster key changed between loads")
	}
	firstID, firstCSR, err := certu.SecondaryIdentity(first)
	if err != nil {
		t.Fatal(err)
	}
	secondID, _, err := certu.SecondaryIdentity(second)
	if err != nil {
		t.Fatal(err)
	}
	if firstID != secondID {
		t.Fatalf("identifiers differ across loads: %s vs %s", firstID, secondID)
	}
	if err := certu.VerifySecondaryCertificateRequest(firstCSR, firstID); err != nil {
		t.Fatal(err)
	}
	if _, err := loadOrGenerateClusterKey(""); err == nil {
		t.Fatal("empty cluster key path was accepted")
	}
}
