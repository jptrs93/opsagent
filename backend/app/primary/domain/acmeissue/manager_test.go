package acmeissue

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"errors"
	"math/big"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

type managerFixture struct {
	*fixture
	secrets *secrets.Manager
	manager *Manager
	now     time.Time
}

func newManagerFixture(t *testing.T, names ...string) *managerFixture {
	t.Helper()
	f := newFixture(t, names...)
	secretsMgr, err := secrets.Initialize(t.TempDir(), f.store)
	if err != nil {
		t.Fatalf("secrets.Initialize: %v", err)
	}
	m := &managerFixture{fixture: f, secrets: secretsMgr, now: testTime}
	m.manager = &Manager{Store: f.store, Secrets: secretsMgr, NodeID: f.nodes[names[0]], Now: func() time.Time { return m.now }}
	return m
}

func acmeSpec(hostname string, method apigen.AcmeChallenge) *apigen.DeploymentSpec {
	spec := statetest.NonEmptySpec()
	spec.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
	spec.Networking.Ingress = []apigen.Ingress{{Hostname: hostname, Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{
		ContainerPort: 8080, PathPrefix: "/", BackendProtocol: apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1,
		CertSource: apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Acme: &apigen.AcmeCertSource{Challenge: method}}}),
	}}}}}
	return spec
}

// publish makes a node publish a hostname: a deployment placed on the node
// with an ACME route for it, and a serving instance.
func (m *managerFixture) publish(name, hostname string, method apigen.AcmeChallenge, node string) (*apigen.DeploymentRecord, *apigen.Instance) {
	m.t.Helper()
	record := statetest.MustCreateDeploymentForNode(m.store, apigen.Context{}, nodes.DefaultSpaceID, name, m.nodes[node], acmeSpec(hostname, method))
	inst := statetest.CreateInstance(m.store, record.Deployment.ID, record.Meta.Version, m.nodes[node], 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	return record, inst
}

func (m *managerFixture) reconcile() time.Time {
	m.t.Helper()
	next, err := m.manager.Reconcile(context.Background())
	if err != nil {
		m.t.Fatalf("Reconcile: %v", err)
	}
	return next
}

func (m *managerFixture) last(hostname string) apigen.AcmeIssuanceAttempt {
	m.t.Helper()
	ids := m.ids(hostname)
	if len(ids) == 0 {
		m.t.Fatalf("%s has no attempt", hostname)
	}
	return m.get(ids[len(ids)-1])
}

func testCertificate(t *testing.T, hostname string, notBefore, notAfter time.Time) (chainPEM, keyPEM []byte) {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	template := &x509.Certificate{SerialNumber: big.NewInt(time.Now().UnixNano()), Subject: pkix.Name{CommonName: hostname}, DNSNames: []string{hostname}, NotBefore: notBefore, NotAfter: notAfter}
	der, err := x509.CreateCertificate(rand.Reader, template, template, &key.PublicKey, key)
	if err != nil {
		t.Fatal(err)
	}
	keyDER, err := x509.MarshalECPrivateKey(key)
	if err != nil {
		t.Fatal(err)
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: keyDER})
}

func (m *managerFixture) register(id uint64, node, hostname string, lifetime time.Duration) error {
	chain, key := testCertificate(m.t, hostname, m.now, m.now.Add(lifetime))
	return Register(context.Background(), m.store, m.secrets, m.nodes[node], id, chain, key)
}

func TestManagerCreatesAnAttemptForAClaimedHostname(t *testing.T) {
	m := newManagerFixture(t, "a", "b")
	m.connect("b", false)
	m.publish("web", "app.example.test", http01, "b")

	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 0 {
		t.Fatalf("attempts = %v, want none while no publishing node is connected", ids)
	}

	m.connect("b", true)
	next := m.reconcile()
	attempt := m.last("app.example.test")
	if attempt.State != stateRequested || attempt.Attempt != 1 || attempt.Method != http01 || attempt.Initiator != m.nodes["b"] || len(attempt.AnsweringNodes) != 1 || attempt.AnsweringNodes[0] != m.nodes["b"] {
		t.Fatalf("attempt = %+v, want a first HTTP-01 attempt that node b initiates and answers", attempt)
	}
	if !next.Equal(m.now.Add(Deadline)) {
		t.Fatalf("next pass at %v, want the deadline of the attempt %v", next, m.now.Add(Deadline))
	}
	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 {
		t.Fatalf("attempts = %v, want the one open attempt", ids)
	}
}

func TestManagerFailsAnAttemptPastItsDeadlineAndRetriesAfterTheDelay(t *testing.T) {
	m := newManagerFixture(t, "a", "b")
	m.publish("web-a", "app.example.test", http01, "a")
	m.publish("web-b", "app.example.test", http01, "b")
	m.reconcile()
	first := m.last("app.example.test")
	if first.Initiator != m.nodes["a"] || len(first.AnsweringNodes) != 2 {
		t.Fatalf("first attempt = %+v, want the lowest publishing node as initiator and both as answering nodes", first)
	}

	m.now = m.now.Add(Deadline - time.Second)
	m.reconcile()
	m.wantState(first.ID, stateRequested)
	m.now = m.now.Add(time.Second)
	m.reconcile()
	failed := m.get(first.ID)
	if failed.State != stateFailed || !failed.Failure.Value.RetryAfter.Equal(m.now.Add(RetryDelay(1))) {
		t.Fatalf("attempt past its deadline = %+v, want Failed with the delay of a first failure", failed)
	}

	next := m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 || !next.Equal(m.now.Add(RetryDelay(1))) {
		t.Fatalf("attempts = %v next = %v, want no attempt before retry_after", ids, next)
	}
	m.now = m.now.Add(RetryDelay(1))
	m.reconcile()
	second := m.last("app.example.test")
	if second.ID == first.ID || second.Attempt != 2 || second.Initiator != m.nodes["b"] {
		t.Fatalf("second attempt = %+v, want attempt 2 from the next publishing node", second)
	}

	if err := ReportFailure(context.Background(), m.store, m.now, m.nodes["b"], second.ID, "dns"); err != nil {
		t.Fatal(err)
	}
	m.now = m.now.Add(RetryDelay(2))
	m.reconcile()
	third := m.last("app.example.test")
	if third.Attempt != 3 || third.Initiator != m.nodes["a"] {
		t.Fatalf("third attempt = %+v, want attempt 3 back on the first node", third)
	}
	if ids := m.ids("app.example.test"); len(ids) != 1 {
		t.Fatalf("attempts kept = %v, want the last one alone while none is issued", ids)
	}
}

func TestManagerRenewsUnderTheInitiatorOfTheLastCertificate(t *testing.T) {
	m := newManagerFixture(t, "a", "b")
	m.publish("web-a", "app.example.test", http01, "a")
	m.publish("web-b", "app.example.test", http01, "b")
	m.reconcile()
	first := m.last("app.example.test")
	if err := ReportFailure(context.Background(), m.store, m.now, m.nodes["a"], first.ID, "dns"); err != nil {
		t.Fatal(err)
	}
	m.now = m.now.Add(RetryDelay(1))
	m.reconcile()
	second := m.last("app.example.test")

	if err := m.register(second.ID, "a", "app.example.test", 90*24*time.Hour); !errors.Is(err, ErrNotInitiator) {
		t.Fatalf("a certificate from a node that is not the initiator: err = %v, want ErrNotInitiator", err)
	}
	if err := m.register(second.ID, "b", "other.example.test", 90*24*time.Hour); !errors.Is(err, ErrInvalidCertificate) {
		t.Fatalf("a certificate for another hostname: err = %v, want ErrInvalidCertificate", err)
	}
	chain, _ := testCertificate(t, "app.example.test", m.now, m.now.Add(time.Hour))
	_, otherKey := testCertificate(t, "app.example.test", m.now, m.now.Add(time.Hour))
	if err := Register(context.Background(), m.store, m.secrets, m.nodes["b"], second.ID, chain, otherKey); !errors.Is(err, ErrInvalidCertificate) {
		t.Fatalf("a certificate with another key: err = %v, want ErrInvalidCertificate", err)
	}
	m.wantState(second.ID, stateRequested)

	issuedAt := m.now
	if err := m.register(second.ID, "b", "app.example.test", 90*24*time.Hour); err != nil {
		t.Fatalf("registering the certificate: %v", err)
	}
	issued := m.get(second.ID)
	if issued.State != stateIssued || !issued.Certificate.Value.NotAfter.Equal(issuedAt.Add(90*24*time.Hour).Truncate(time.Second)) {
		t.Fatalf("issued attempt = %+v", issued)
	}
	meta, ok := m.secrets.MetaByRef(issued.Certificate.Value.Secret.Ref())
	if !ok || meta.SpaceID != 0 || meta.Key != CertSecretName("app.example.test") || meta.Version != 1 {
		t.Fatalf("certificate secret = %+v, want version 1 of the internal secret of the hostname in space 0", meta)
	}

	next := m.reconcile()
	renewAt := issued.Certificate.Value.NotAfter.Add(-issued.Certificate.Value.NotAfter.Sub(issued.Certificate.Value.NotBefore) / 3)
	if ids := m.ids("app.example.test"); len(ids) != 1 || !next.Equal(renewAt) {
		t.Fatalf("attempts = %v next = %v, want no attempt before the renewal at %v", ids, next, renewAt)
	}
	m.now = renewAt
	m.reconcile()
	renewal := m.last("app.example.test")
	if renewal.ID == issued.ID || renewal.Attempt != 1 || renewal.Initiator != m.nodes["b"] {
		t.Fatalf("renewal = %+v, want attempt 1 from the initiator of the last certificate", renewal)
	}
	if ids := m.ids("app.example.test"); len(ids) != 2 {
		t.Fatalf("attempts kept = %v, want the last issued one and the renewal", ids)
	}
	if err := m.register(renewal.ID, "b", "app.example.test", 90*24*time.Hour); err != nil {
		t.Fatalf("registering the renewal: %v", err)
	}
	renewed := m.get(renewal.ID)
	meta, ok = m.secrets.MetaByRef(renewed.Certificate.Value.Secret.Ref())
	if !ok || meta.SecretID != issued.Certificate.Value.Secret.SecretID || meta.Version != 2 {
		t.Fatalf("renewed certificate secret = %+v, want version 2 of the same secret", meta)
	}
	if ids := m.ids("app.example.test"); len(ids) != 1 || ids[0] != renewal.ID {
		t.Fatalf("attempts kept = %v, want the renewal alone", ids)
	}
	if err := m.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestManagerClosesAnAttemptWhenTheMethodChanges(t *testing.T) {
	m := newManagerFixture(t, "a")
	record, _ := m.publish("web", "app.example.test", http01, "a")
	m.reconcile()
	first := m.last("app.example.test")

	updated := statetest.UpdateDeploymentSpec(m.store, apigen.Context{}, record.Deployment.ID, acmeSpec("app.example.test", tlsAlpn01))
	statetest.CreateInstance(m.store, updated.Deployment.ID, updated.Meta.Version, m.nodes["a"], 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	m.reconcile()
	closed := m.get(first.ID)
	if closed.State != stateFailed || closed.Failure.Value.RetryAfter.After(m.now) {
		t.Fatalf("attempt of the old method = %+v, want Failed with no delay", closed)
	}
	m.reconcile()
	second := m.last("app.example.test")
	if second.ID == first.ID || second.Method != tlsAlpn01 || second.Attempt != 1 {
		t.Fatalf("attempt after the method changed = %+v, want a first TLS-ALPN-01 attempt", second)
	}
}

func TestManagerDeletesTheAttemptsAndTheCertificateOfAnUnclaimedHostname(t *testing.T) {
	m := newManagerFixture(t, "a")
	record, inst := m.publish("web", "app.example.test", http01, "a")
	m.reconcile()
	attempt := m.last("app.example.test")
	if err := m.register(attempt.ID, "a", "app.example.test", 90*24*time.Hour); err != nil {
		t.Fatal(err)
	}
	ref := m.get(attempt.ID).Certificate.Value.Secret.Ref()

	statetest.SetInstanceState(m.store, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 {
		t.Fatalf("attempts = %v, want the issued one while the deployment still claims the hostname", ids)
	}
	statetest.DeleteDeployment(m.store, apigen.Context{}, record.Deployment.ID)
	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 0 {
		t.Fatalf("attempts = %v, want none once no route claims the hostname", ids)
	}
	if _, ok := m.secrets.MetaByRef(ref); ok {
		t.Fatal("the certificate secret outlived the last claim of its hostname")
	}
	if err := m.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestManagerCarriesOverACertificateThePrimaryObtained(t *testing.T) {
	m := newManagerFixture(t, "a", "b")
	m.publish("web", "app.example.test", http01, "b")
	m.publish("bound", "bound.example.test", http01, "b")
	chain, key := testCertificate(t, "app.example.test", m.now.Add(-time.Hour), m.now.Add(80*24*time.Hour))
	value := append(append([]byte{}, chain...), key...)
	old, err := m.secrets.Create(legacyCertSecretPrefix+"app.example.test", value, 0, nodes.DefaultSpaceID, 0)
	if err != nil {
		t.Fatal(err)
	}
	boundChain, boundKey := testCertificate(t, "bound.example.test", m.now.Add(-time.Hour), m.now.Add(80*24*time.Hour))
	boundOld, err := m.secrets.Create(legacyCertSecretPrefix+"bound.example.test", append(boundChain, boundKey...), 0, nodes.DefaultSpaceID, 0)
	if err != nil {
		t.Fatal(err)
	}
	statetest.MustCreateDeploymentForNode(m.store, apigen.Context{}, nodes.DefaultSpaceID, "reader", m.nodes["b"], statetest.EnvRefSpec(nil, map[string]apigen.ValueRef{"CERT": boundOld.Ref()}))
	if err := m.secrets.SetInternal(secrets.LegacyAcmeAccount, []byte("account-key")); err != nil {
		t.Fatal(err)
	}

	m.reconcile()
	if _, ok := secrets.IDByNameInSpace(m.store.Queries(), 0, secrets.LegacyAcmeAccount); ok {
		t.Fatal("the primary's account key outlived the pass that carried its certificates over")
	}
	carried := m.last("app.example.test")
	if carried.State != stateIssued || carried.Initiator != m.nodes["a"] || carried.Method != http01 {
		t.Fatalf("carried attempt = %+v, want Issued with the primary's node as initiator", carried)
	}
	got, err := m.secrets.RevealByRef(carried.Certificate.Value.Secret.Ref())
	if err != nil || string(got) != string(value) {
		t.Fatalf("carried certificate differs from the old one: err=%v", err)
	}
	if meta, _ := m.secrets.MetaByRef(carried.Certificate.Value.Secret.Ref()); meta.SpaceID != 0 || meta.Key != CertSecretName("app.example.test") {
		t.Fatalf("carried secret = %+v", meta)
	}
	if _, ok := m.secrets.MetaByRef(old.Ref()); ok {
		t.Fatal("the old secret stayed though nothing binds it")
	}
	if bound := m.last("bound.example.test"); bound.State != stateIssued {
		t.Fatalf("bound hostname attempt = %+v, want Issued", bound)
	}
	if _, ok := m.secrets.MetaByRef(boundOld.Ref()); !ok {
		t.Fatal("the old secret of a hostname was deleted though a deployment binds it")
	}

	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 || ids[0] != carried.ID {
		t.Fatalf("attempts after a second pass = %v, want the carried one alone", ids)
	}
}

func TestManagerAdoptsNoCertificateSecretOnceThePrimaryHoldsNoAccount(t *testing.T) {
	m := newManagerFixture(t, "a", "b")
	chain, key := testCertificate(t, "app.example.test", m.now.Add(-time.Hour), m.now.Add(80*24*time.Hour))
	planted, err := m.secrets.Create(legacyCertSecretPrefix+"app.example.test", append(chain, key...), 0, nodes.DefaultSpaceID, 0)
	if err != nil {
		t.Fatal(err)
	}
	m.publish("web", "app.example.test", http01, "b")

	m.reconcile()
	attempt := m.last("app.example.test")
	if attempt.State != stateRequested || attempt.Initiator != m.nodes["b"] {
		t.Fatalf("attempt = %+v, want one Requested of the publishing node: a secret under the old name is not a certificate of the hostname", attempt)
	}
	if _, ok := m.secrets.MetaByRef(planted.Ref()); !ok {
		t.Fatal("the secret of a user was deleted")
	}
	if _, ok := secrets.IDByNameInSpace(m.store.Queries(), 0, CertSecretName("app.example.test")); ok {
		t.Fatal("the planted value was written as the certificate of the hostname")
	}
}

func TestANodeIsGivenTheCertificateOfAHostnameItPublishes(t *testing.T) {
	m := newManagerFixture(t, "a", "b", "c")
	m.publish("web", "app.example.test", http01, "b")
	if err := m.secrets.SetInternal(secrets.InternalPrefix+"cluster.ca.key", []byte("ca-key")); err != nil {
		t.Fatal(err)
	}
	ca, ok := secrets.IDByNameInSpace(m.store.Queries(), 0, secrets.InternalPrefix+"cluster.ca.key")
	if !ok {
		t.Fatal("internal secret missing")
	}
	m.reconcile()
	attempt := m.last("app.example.test")
	if err := m.register(attempt.ID, "b", "app.example.test", 90*24*time.Hour); err != nil {
		t.Fatal(err)
	}
	ref := m.get(attempt.ID).Certificate.Value.Secret.Ref()
	ctx := context.Background()

	values, err := m.secrets.ResolveForNode(ctx, m.nodes["b"], []apigen.ValueRef{ref})
	if err != nil || values[ref] == "" {
		t.Fatalf("the publishing node asked for the certificate: err=%v", err)
	}
	if _, err := m.secrets.ResolveForNode(ctx, m.nodes["c"], []apigen.ValueRef{ref}); !errors.Is(err, secrets.ErrNotNodeDependent) {
		t.Fatalf("a node that does not publish the hostname asked for the certificate: err = %v, want ErrNotNodeDependent", err)
	}
	if _, err := m.secrets.ResolveForNode(ctx, m.nodes["b"], []apigen.ValueRef{{ID: ca, Version: 1}}); !errors.Is(err, secrets.ErrNotNodeDependent) {
		t.Fatalf("a node asked for an internal secret its projection does not name: err = %v, want ErrNotNodeDependent", err)
	}

	own := &secrets.NodeProvider{Secrets: m.secrets}
	own.NodeID.Store(m.nodes["a"])
	if _, held := own.ResolveSecret(ref); held {
		t.Fatal("the primary's own node resolved the certificate of a hostname it does not publish")
	}
	own.NodeID.Store(m.nodes["b"])
	if value, held := own.ResolveSecret(ref); !held || value == "" {
		t.Fatal("the primary's own node did not resolve the certificate of a hostname it publishes")
	}
}
