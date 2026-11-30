package clusterhandler

import (
	"context"
	"crypto/x509"
	"encoding/pem"
	"errors"
	"net/netip"
	"path/filepath"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// During a rollover a node runs two versions of one deployment. Each instance
// is issued the names of the version it pins.
func TestIssuedTLSIsIssuedFromTheRequestedDeploymentVersion(t *testing.T) {
	dir := t.TempDir()
	store := state.Open(filepath.Join(dir, "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	mgr, err := secrets.Initialize(dir, store)
	if err != nil {
		t.Fatal(err)
	}
	handler := &Handler{store: store, issuedTLS: &pki.Issuer{Secrets: mgr}}
	node := nodes.EnsurePrimaryNode(store, "worker", "worker", netip.MustParseAddr("10.0.0.1"), "")
	spec := func(extraName string) *apigen.DeploymentSpec {
		s := statetest.SpecWithVersion("latest")
		s.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
		s.Container().Runtime.IssuedTlsMount = apigen.Some(apigen.IssuedTLSMount{ContainerPath: "/tls", ExtraNames: []string{extraName}})
		return s
	}
	first := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, 1, "api", node.ID, spec("one.example.com"))
	statetest.CreateInstance(store, first.Deployment.ID, first.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING)
	second := statetest.UpdateDeploymentSpec(store, apigen.Context{}, first.Deployment.ID, spec("two.example.com"))
	statetest.CreateInstance(store, second.Deployment.ID, second.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)

	ctx := apigen.Context{Ctx: context.WithValue(context.Background(), machineCtxKey{}, "worker")}
	names := func(version uint32) []string {
		t.Helper()
		res, err := handler.GetV1ClusterIssuedTls(ctx, &apigen.ClusterIssuedTLSRequest{DeploymentID: first.Deployment.ID, DeploymentVersion: version})
		if err != nil {
			t.Fatalf("issue for version %d: %v", version, err)
		}
		block, _ := pem.Decode(res.CertPem)
		cert, err := x509.ParseCertificate(block.Bytes)
		if err != nil {
			t.Fatal(err)
		}
		return cert.DNSNames
	}
	if got := names(first.Meta.Version); !slices.Contains(got, "one.example.com") || slices.Contains(got, "two.example.com") {
		t.Fatalf("names of version %d = %v, want that version's extra name", first.Meta.Version, got)
	}
	if got := names(second.Meta.Version); !slices.Contains(got, "two.example.com") || slices.Contains(got, "one.example.com") {
		t.Fatalf("names of version %d = %v, want that version's extra name", second.Meta.Version, got)
	}
	if _, err := handler.GetV1ClusterIssuedTls(ctx, &apigen.ClusterIssuedTLSRequest{DeploymentID: first.Deployment.ID, DeploymentVersion: second.Meta.Version + 1}); !errors.Is(err, clusterForbiddenErr) {
		t.Fatalf("a version with no instance on the node: %v, want forbidden", err)
	}
}
