package migration

import (
	"bytes"
	"crypto/ecdh"
	"crypto/rand"
	"encoding/json"
	"fmt"
	"net/netip"
	"path/filepath"
	"testing"

	"github.com/go-webauthn/webauthn/protocol/webauthncbor"
	"github.com/go-webauthn/webauthn/protocol/webauthncose"
	"github.com/go-webauthn/webauthn/webauthn"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

type cluster struct {
	dir     string
	store   *state.Engine
	secrets *secrets.Manager
	cfg     *systemconfig.Service
}

func open(t *testing.T) cluster {
	t.Helper()
	dir := t.TempDir()
	store := statetest.Open(filepath.Join(dir, "primary.db"))
	t.Cleanup(func() { store.Close() })
	mgr, err := secrets.Initialize(dir, store)
	if err != nil {
		t.Fatal(err)
	}
	cfg, err := systemconfig.InitializeService(store, *systemconfig.Default(systemconfig.DefaultInitial()))
	if err != nil {
		t.Fatal(err)
	}
	return cluster{dir, store, mgr, cfg}
}

func (c cluster) readiness() *apigen.MigrationReadiness { return Readiness(c.store, c.cfg, nil) }

func TestAClusterIsReadyOnceTheRootAndEveryWorkerArePrepared(t *testing.T) {
	c := open(t)
	if r := c.readiness(); r.Ready || r.RootPrepared || len(r.Nodes) != 0 || len(r.Blockers) != 0 {
		t.Fatalf("a new cluster reads %+v", r)
	}
	if _, err := c.secrets.RotateRootKey(c.store.Self()); err != nil {
		t.Fatal(err)
	}
	if r := c.readiness(); !r.Ready || !r.RootPrepared {
		t.Fatalf("a cluster of one node with a root key reads %+v", r)
	}
	worker := statetest.EnsureNode(c.store, "worker", "worker-cn", netip.MustParseAddr("192.0.2.2"), "")
	r := c.readiness()
	if r.Ready || len(r.Nodes) != 1 || r.Nodes[0].NodeID != worker || r.Nodes[0].Name != "worker" || r.Nodes[0].KeyStated {
		t.Fatalf("with a worker that stated no key the cluster reads %+v", r)
	}
	if _, err := c.store.Queries().SetMigrationNodeKey(t.Context(), worker, bytes.Repeat([]byte{1}, 32)); err != nil {
		t.Fatal(err)
	}
	if r := c.readiness(); !r.Ready || !r.Nodes[0].KeyStated {
		t.Fatalf("with the key of the worker the cluster reads %+v", r)
	}
	gone := statetest.EnsureNode(c.store, "gone", "gone-cn", netip.MustParseAddr("192.0.2.3"), "")
	if c.readiness().Ready {
		t.Fatal("a second worker that stated no key leaves the cluster ready")
	}
	if _, err := statetest.EvictNode(c.store, c.store.Self(), gone); err != nil {
		t.Fatal(err)
	}
	if r := c.readiness(); !r.Ready || len(r.Nodes) != 1 {
		t.Fatalf("after the eviction of the second worker the cluster reads %+v", r)
	}
}

func TestThePublicFoundingNamesTheLeaderAndEveryWorkerKey(t *testing.T) {
	c := open(t)
	if _, held := PublicFounding(c.store.Queries()); held {
		t.Fatal("a cluster with no root key holds public founding material")
	}
	if _, err := c.secrets.RotateRootKey(c.store.Self()); err != nil {
		t.Fatal(err)
	}
	key := bytes.Repeat([]byte{7}, 32)
	if _, err := c.store.Queries().SetMigrationNodeKey(t.Context(), 9, key); err != nil {
		t.Fatal(err)
	}
	p, held := PublicFounding(c.store.Queries())
	prepared, _ := secrets.Founding(c.store.Queries())
	if !held || len(p.NodeSigningPublicKeys) != 2 || !bytes.Equal(p.NodeSigningPublicKeys[9], key) ||
		!bytes.Equal(p.NodeSigningPublicKeys[c.store.Self().ID], prepared.LeaderSigningPublicKey) {
		t.Fatalf("the public founding names the keys %x", p.NodeSigningPublicKeys)
	}
	if !bytes.Equal(p.RootCommitment, prepared.Root.Commitment()) || !bytes.Equal(p.TenantID, prepared.TenantID) || len(p.RecoverySlots) != 2 {
		t.Fatal("the public founding is not the one the cluster holds")
	}
	raw, err := json.Marshal(p)
	if err != nil {
		t.Fatal(err)
	}
	if bytes.Contains(raw, []byte("sealed_master")) {
		t.Fatal("the public founding carries the sealed master")
	}
}

func credential(t *testing.T, key any) apigen.WebAuthnCredential {
	t.Helper()
	cose, err := webauthncbor.Marshal(key)
	if err != nil {
		t.Fatal(err)
	}
	data, err := json.Marshal(webauthn.Credential{ID: []byte("id"), PublicKey: cose})
	if err != nil {
		t.Fatal(err)
	}
	return apigen.WebAuthnCredential{ID: []byte("id"), Data: data}
}

func ec2(t *testing.T, alg webauthncose.COSEAlgorithmIdentifier, id webauthncose.COSEEllipticCurve, curve ecdh.Curve) webauthncose.EC2PublicKeyData {
	t.Helper()
	key, err := curve.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	point := key.PublicKey().Bytes()[1:]
	return webauthncose.EC2PublicKeyData{
		PublicKeyData: webauthncose.PublicKeyData{KeyType: int64(webauthncose.EllipticKey), Algorithm: int64(alg)},
		Curve:         int64(id),
		XCoord:        point[:len(point)/2],
		YCoord:        point[len(point)/2:],
	}
}

func TestAPasskeyThatIsNotES256Blocks(t *testing.T) {
	es256Key := credential(t, ec2(t, webauthncose.AlgES256, webauthncose.P256, ecdh.P256()))
	user := func(id uint64, name string, credentials ...apigen.WebAuthnCredential) apigen.User {
		return apigen.User{ID: id, Name: apigen.Some(name), Authentication: apigen.UserAuthentication{Credentials: credentials}}
	}
	got := passkeyBlockers([]apigen.User{
		user(1, "none"),
		user(2, "es256", es256Key, es256Key),
		user(3, "es384", es256Key, credential(t, ec2(t, webauthncose.AlgES384, webauthncose.P384, ecdh.P384()))),
		user(4, "eddsa", credential(t, webauthncose.OKPPublicKeyData{
			PublicKeyData: webauthncose.PublicKeyData{KeyType: int64(webauthncose.OctetKey), Algorithm: int64(webauthncose.AlgEdDSA)},
			Curve:         int64(webauthncose.Ed25519), XCoord: bytes.Repeat([]byte{1}, 32),
		})),
		user(5, "unreadable", apigen.WebAuthnCredential{ID: []byte("id"), Data: []byte("{")}),
		user(6, "off-curve", credential(t, webauthncose.EC2PublicKeyData{
			PublicKeyData: webauthncose.PublicKeyData{KeyType: int64(webauthncose.EllipticKey), Algorithm: int64(webauthncose.AlgES256)},
			Curve:         int64(webauthncose.P256), XCoord: bytes.Repeat([]byte{1}, 32), YCoord: bytes.Repeat([]byte{2}, 32),
		})),
	})
	if got := blockers(got); got != "PASSKEY_ALGORITHM 3 es384; PASSKEY_ALGORITHM 4 eddsa; PASSKEY_ALGORITHM 5 unreadable; PASSKEY_ALGORITHM 6 off-curve; " {
		t.Fatalf("blockers: %s", got)
	}
}

var kinds = map[apigen.MigrationBlockerKind]string{
	apigen.MigrationBlockerKind_MIGRATION_BLOCKER_KIND_PASSKEY_ALGORITHM: "PASSKEY_ALGORITHM",
	apigen.MigrationBlockerKind_MIGRATION_BLOCKER_KIND_HTTP_BESIDE_HTTPS: "HTTP_BESIDE_HTTPS",
	apigen.MigrationBlockerKind_MIGRATION_BLOCKER_KIND_LISTEN_HOSTNAME:   "LISTEN_HOSTNAME",
	apigen.MigrationBlockerKind_MIGRATION_BLOCKER_KIND_ANY_NODE_LISTENER: "ANY_NODE_LISTENER",
}

func blockers(bs []apigen.MigrationBlocker) string {
	var out string
	for _, b := range bs {
		out += fmt.Sprintf("%s %d %s; ", kinds[b.Kind], b.ID, b.Name)
	}
	return out
}

func TestListenersTheNextFormatCannotHoldBlock(t *testing.T) {
	c := open(t)
	set := func(change func(*apigen.ClusterSettings)) []apigen.MigrationBlocker {
		t.Helper()
		settings := c.cfg.Snapshot().Settings
		change(&settings)
		if err := c.cfg.UpdateSettingsInternal(settings); err != nil {
			t.Fatal(err)
		}
		return settingBlockers(c.cfg)
	}
	names := blockers
	if got := settingBlockers(c.cfg); len(got) != 0 {
		t.Fatalf("the default settings block: %s", names(got))
	}
	got := set(func(s *apigen.ClusterSettings) { s.HttpWeb.Enabled = systemconfig.BoolLiteral(true) })
	if names(got) != "HTTP_BESIDE_HTTPS 0 http_web.enabled; " {
		t.Fatalf("HTTP beside HTTPS: %s", names(got))
	}
	got = set(func(s *apigen.ClusterSettings) {
		s.HttpWeb.Listen = systemconfig.StringLiteral("localhost:8080")
		s.HttpsWeb.Enabled = systemconfig.BoolLiteral(false)
		s.HttpsWeb.Listen = systemconfig.StringLiteral("web.example:443")
	})
	if names(got) != "LISTEN_HOSTNAME 0 http_web.listen; " {
		t.Fatalf("an HTTP listener on a host name: %s", names(got))
	}
	got = set(func(s *apigen.ClusterSettings) {
		s.HttpsWeb.Enabled = systemconfig.BoolLiteral(true)
		s.HttpWeb.Enabled = systemconfig.BoolLiteral(false)
		s.Cluster.Listen = systemconfig.StringLiteral("primary.example:9443")
	})
	if names(got) != "LISTEN_HOSTNAME 0 https_web.listen; LISTEN_HOSTNAME 0 cluster.listen; " {
		t.Fatalf("HTTPS and cluster listeners on host names: %s", names(got))
	}
	got = set(func(s *apigen.ClusterSettings) {
		s.HttpsWeb.Listen = systemconfig.StringLiteral("[2001:db8::1]:443")
		s.Cluster.Listen = systemconfig.StringLiteral("192.0.2.1:9443")
	})
	if len(got) != 0 {
		t.Fatalf("listeners on addresses block: %s", names(got))
	}
}

func TestAnIngressThatListensOnAnyNodeBlocks(t *testing.T) {
	listen := func(node apigen.IngressNodeValueOneof) apigen.DeploymentSpec {
		return apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Ingress: []apigen.Ingress{{Hostname: "a.example", Listen: []apigen.IngressListen{{}, {Node: apigen.Some(apigen.IngressNode{Value: node})}}}}}}
	}
	version := func(id uint64, name string, spec apigen.DeploymentSpec) *apigen.DeploymentRecord {
		return &apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: id, Name: name, Spec: spec}}
	}
	anyNode := listen(apigen.IngressNodeValueOneof{Any: &apigen.AnyNode{}})
	got := listenerBlockers([]*apigen.DeploymentRecord{
		version(1, "plain", apigen.DeploymentSpec{}),
		version(2, "specific", listen(apigen.IngressNodeValueOneof{Specific: &apigen.SpecificNode{NodeID: 1}})),
		version(3, "any", anyNode),
		version(3, "any", anyNode),
		version(4, "was-any", anyNode),
		version(4, "was-any", apigen.DeploymentSpec{}),
	})
	if got := blockers(got); got != "ANY_NODE_LISTENER 3 any; ANY_NODE_LISTENER 4 was-any; " {
		t.Fatalf("blockers: %s", got)
	}
}

func TestASettingThatPinsASecretOfASpaceIsListed(t *testing.T) {
	c := open(t)
	if got := c.readiness().SettingSecrets; len(got) != 0 {
		t.Fatalf("the default settings pin %+v", got)
	}
	inSpace, err := c.secrets.SetByName("github.token", []byte("in a space"))
	if err != nil {
		t.Fatal(err)
	}
	system, err := c.secrets.CreateInSystemSpace("backup.key", []byte("system"), c.store.Self())
	if err != nil {
		t.Fatal(err)
	}
	settings := c.cfg.Snapshot().Settings
	settings.Repo.GithubToken = apigen.Some(inSpace.Ref().Secret())
	settings.Backup.S3SecretAccessKey = apigen.Some(inSpace.Ref().Secret())
	settings.LargeAssets.UseSeparateS3 = systemconfig.BoolLiteral(true)
	settings.LargeAssets.S3SecretAccessKey = apigen.Some(system.Ref().Secret())
	if err := c.cfg.UpdateSettingsInternal(settings); err != nil {
		t.Fatal(err)
	}
	r := c.readiness()
	if got := r.SettingSecrets; len(got) != 1 || got[0].Setting != "repo.github_token" || got[0].Secret != "github.token" || got[0].Space != "global" || len(r.Blockers) != 0 {
		t.Fatalf("setting secrets %+v, blockers %s", got, blockers(r.Blockers))
	}
	settings.Backup.Enabled = systemconfig.BoolLiteral(true)
	if err := c.cfg.UpdateSettingsInternal(settings); err != nil {
		t.Fatal(err)
	}
	if got := c.readiness().SettingSecrets; len(got) != 2 || got[1].Setting != "backup.s3_secret_access_key" {
		t.Fatalf("with the backup on: %+v", got)
	}
}
