package acmeissue

import (
	"bytes"
	"context"
	"errors"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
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
	// The deadline of an attempt counts from the time the engine stamped its last write, which is the wall clock.
	m := &managerFixture{fixture: f, secrets: secretsMgr, now: time.UnixMilli(time.Now().UnixMilli())}
	m.manager = &Manager{Store: f.store, Secrets: secretsMgr, Now: func() time.Time { return m.now }}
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
	inst := statetest.CreateInstance(m.store, record.Deployment.ID, record.Version(), m.nodes[node], 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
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

func (m *managerFixture) writtenAt(id uint64) time.Time {
	m.t.Helper()
	row, err := m.store.Queries().GetAcmeIssuanceAttempt(context.Background(), id)
	if err != nil {
		m.t.Fatalf("reading attempt %d: %v", id, err)
	}
	return time.UnixMilli(row.Meta.Acceptance.Time)
}

func (m *managerFixture) last(hostname string) apigen.AcmeIssuanceAttempt {
	m.t.Helper()
	ids := m.ids(hostname)
	if len(ids) == 0 {
		m.t.Fatalf("%s has no attempt", hostname)
	}
	return m.get(ids[len(ids)-1])
}

func (m *managerFixture) register(id uint64, node, hostname string, lifetime time.Duration) error {
	chain, key := statetest.Certificate(hostname, m.now, m.now.Add(lifetime))
	return statetest.AcmeCertificate(m.store, m.nodes[node], id, chain, key)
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
	if !next.Equal(m.now.Add(apigen.AcmeAttemptDeadline)) {
		t.Fatalf("next pass at %v, want the deadline of the attempt %v", next, m.now.Add(apigen.AcmeAttemptDeadline))
	}
	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 {
		t.Fatalf("attempts = %v, want the one open attempt", ids)
	}
}

// A pass decides on the attempts it read. A node that writes an attempt
// after that read makes the failure of the pass stale: the pass leaves the
// attempt as the node wrote it and asks for a pass at once, which reads the
// attempt again and counts its deadline from the write of the node.
func TestManagerReadsAgainAnAttemptThatWasWrittenSinceItsPassReadIt(t *testing.T) {
	m := newManagerFixture(t, "a")
	m.publish("web-a", "app.example.test", http01, "a")
	m.reconcile()
	attempt := m.last("app.example.test")

	m.now = m.writtenAt(attempt.ID).Add(apigen.AcmeAttemptDeadline)
	m.manager.afterRead = func() {
		m.manager.afterRead = nil
		if err := m.postAnswer(attempt.ID, "a", "t", "k"); err != nil {
			t.Fatal(err)
		}
	}
	if next := m.reconcile(); !next.Equal(m.now) {
		t.Fatalf("next pass at %v, want a pass at once, %v", next, m.now)
	}
	m.wantState(attempt.ID, stateChallengePosted)

	posted := m.writtenAt(attempt.ID)
	m.now = posted.Add(apigen.AcmeAttemptDeadline - time.Second)
	if next := m.reconcile(); !next.Equal(posted.Add(apigen.AcmeAttemptDeadline)) {
		t.Fatalf("next pass at %v, want the deadline counted from the write of the node, %v", next, posted.Add(apigen.AcmeAttemptDeadline))
	}
	m.wantState(attempt.ID, stateChallengePosted)
	m.now = posted.Add(apigen.AcmeAttemptDeadline)
	m.reconcile()
	m.wantState(attempt.ID, stateFailed)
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

	m.now = m.writtenAt(first.ID).Add(apigen.AcmeAttemptDeadline - time.Second)
	m.reconcile()
	m.wantState(first.ID, stateRequested)
	m.now = m.now.Add(time.Second)
	m.reconcile()
	failed := m.get(first.ID)
	if failed.State != stateFailed || !failed.Failure.Value.RetryAfter.Equal(m.now.Add(apigen.AcmeRetryDelay(1))) {
		t.Fatalf("attempt past its deadline = %+v, want Failed with the delay of a first failure", failed)
	}

	next := m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 || !next.Equal(m.now.Add(apigen.AcmeRetryDelay(1))) {
		t.Fatalf("attempts = %v next = %v, want no attempt before retry_after", ids, next)
	}
	m.now = m.now.Add(apigen.AcmeRetryDelay(1))
	m.reconcile()
	second := m.last("app.example.test")
	if second.ID == first.ID || second.Attempt != 2 || second.Initiator != m.nodes["b"] {
		t.Fatalf("second attempt = %+v, want attempt 2 from the next publishing node", second)
	}

	if err := m.fail(second.ID, "b", "dns", m.written(second.ID).Add(apigen.AcmeRetryDelay(2))); err != nil {
		t.Fatal(err)
	}
	m.now = m.now.Add(apigen.AcmeRetryDelay(2))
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
	if err := m.fail(first.ID, "a", "dns", m.now.Add(apigen.AcmeRetryDelay(1))); err != nil {
		t.Fatal(err)
	}
	m.now = m.now.Add(apigen.AcmeRetryDelay(1))
	m.reconcile()
	second := m.last("app.example.test")

	m.wantNoAccess(m.register(second.ID, "a", "app.example.test", 90*24*time.Hour), state.ErrNotInitiator)
	m.wantCertificateRule(m.register(second.ID, "b", "other.example.test", 90*24*time.Hour), apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_INVALID)
	chain, _ := statetest.Certificate("app.example.test", m.now, m.now.Add(time.Hour))
	_, otherKey := statetest.Certificate("app.example.test", m.now, m.now.Add(time.Hour))
	m.wantCertificateRule(statetest.AcmeCertificate(m.store, m.nodes["b"], second.ID, chain, otherKey), apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_INVALID)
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
	if !ok || meta.SpaceID != 0 || meta.Key != laws.AcmeCertificateSecretName("app.example.test") || meta.Version != 1 {
		t.Fatalf("certificate secret = %+v, want version 1 of the internal secret of the hostname in space 0", meta)
	}
	value, err := m.secrets.RevealByRef(issued.Certificate.Value.Secret.Ref())
	if err != nil || !bytes.HasPrefix(value, []byte("-----BEGIN CERTIFICATE-----")) || !bytes.Contains(value, []byte("EC PRIVATE KEY")) {
		t.Fatalf("the secrets store opens the certificate secret as %d bytes, %v: want the chain and the key the node stated", len(value), err)
	}
	if byName, err := m.secrets.RevealInternal(laws.AcmeCertificateSecretName("app.example.test")); err != nil || !bytes.Equal(byName, value) {
		t.Fatalf("the secrets store opens the secret by its name as %d bytes, %v: want the value of its newest version", len(byName), err)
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
	statetest.CreateInstance(m.store, updated.Deployment.ID, updated.Version(), m.nodes["a"], 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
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

func TestManagerKeepsTheCertificateOfAnUnclaimedHostname(t *testing.T) {
	m := newManagerFixture(t, "a")
	m.store.HoldScheduler(true)
	record, inst := m.publish("web", "app.example.test", http01, "a")
	m.reconcile()
	attempt := m.last("app.example.test")
	if err := m.register(attempt.ID, "a", "app.example.test", 90*24*time.Hour); err != nil {
		t.Fatal(err)
	}
	ref := m.get(attempt.ID).Certificate.Value.Secret.Ref()

	statetest.SetInstanceState(m.store, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	statetest.DeleteDeployment(m.store, apigen.Context{}, record.Deployment.ID)
	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 || ids[0] != attempt.ID {
		t.Fatalf("attempts = %v, want the issued one kept once no route claims the hostname", ids)
	}
	if _, ok := m.secrets.MetaByRef(ref); !ok {
		t.Fatal("the certificate secret was deleted with the last claim of its hostname")
	}

	m.publish("web2", "app.example.test", http01, "a")
	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 || ids[0] != attempt.ID {
		t.Fatalf("attempts = %v, want no order for a hostname whose certificate is still good", ids)
	}
	if err := m.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestManagerClosesTheOpenAttemptOfAnUnclaimedHostname(t *testing.T) {
	m := newManagerFixture(t, "a")
	m.store.HoldScheduler(true)
	record, inst := m.publish("web", "app.example.test", http01, "a")
	m.reconcile()
	open := m.last("app.example.test")

	statetest.SetInstanceState(m.store, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	statetest.DeleteDeployment(m.store, apigen.Context{}, record.Deployment.ID)
	m.reconcile()
	closed := m.get(open.ID)
	if closed.State != stateFailed || closed.Failure.Value.RetryAfter.After(m.now) {
		t.Fatalf("the attempt of an unclaimed hostname = %+v, want Failed with no delay", closed)
	}
	m.reconcile()
	if ids := m.ids("app.example.test"); len(ids) != 1 {
		t.Fatalf("attempts = %v, want the closed one alone while no route claims the hostname", ids)
	}

	m.publish("web2", "app.example.test", http01, "a")
	m.reconcile()
	if next := m.last("app.example.test"); next.ID == open.ID || !next.State.Open() {
		t.Fatalf("the attempt after the hostname is claimed again = %+v, want a new open attempt at once", next)
	}
	if err := m.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestANodeIsGivenTheCertificateOfAHostnameItPublishes(t *testing.T) {
	m := newManagerFixture(t, "a", "b", "c")
	m.publish("web", "app.example.test", http01, "b")
	if err := m.secrets.SetInternal(laws.InternalSecretPrefix+"cluster.ca.key", []byte("ca-key")); err != nil {
		t.Fatal(err)
	}
	ca, ok := secrets.IDByNameInSpace(m.store.Queries(), 0, laws.InternalSecretPrefix+"cluster.ca.key")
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

	if values, err := m.secrets.ResolveForNode(ctx, m.nodes["b"], []apigen.ValueRef{ref}); err != nil || values[ref] == "" {
		t.Fatalf("a node that publishes the hostname did not resolve its certificate: %v", err)
	}
}
