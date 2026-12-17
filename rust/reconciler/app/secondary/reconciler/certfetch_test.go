package reconciler

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/acmenode"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/netmapstate"
)

func issuedAttempt(id uint64, hostname string, ref apigen.ValueRef) apigen.AcmeIssuanceAttempt {
	return apigen.AcmeIssuanceAttempt{ID: id, Hostname: hostname, State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED,
		Certificate: apigen.Some(apigen.AcmeIssuedCertificate{Secret: ref.Secret()})}
}

func TestSweepKeepsTheCertificateSecretTheProjectionNames(t *testing.T) {
	store, inputs := retentionTestStore(t)
	withRetentionAssetDir(t)
	writeInstance(t, store, 11, referencingConfig(3), apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, true)
	holder := acmenode.NewHolder()
	holder.Set(heldAttempts(issuedAttempt(1, "app.test", vr(2))), false)

	sweepRuntimeInputs(context.Background(), store, inputs, holder, nil)

	if _, ok := inputs.ResolveSecret(vr(2)); !ok {
		t.Fatal("the certificate secret of an issued attempt was dropped though no instance names it")
	}
	if _, ok := inputs.ResolvePlainValue(vr(3)); ok {
		t.Fatal("an unreferenced plain value survived a sweep that had every certificate secret")
	}
}

// The bundle serves the old certificate of a hostname until the node holds
// the new one, so the old secret is not dropped before then.
func TestSweepDropsNoSecretWhileACertificateOfTheProjectionIsNotHeld(t *testing.T) {
	store, inputs := retentionTestStore(t)
	assetDir := withRetentionAssetDir(t, "4@1", "9@1")
	writeInstance(t, store, 11, referencingConfig(3), apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, true)
	holder := acmenode.NewHolder()
	holder.Set(heldAttempts(issuedAttempt(1, "app.test", apigen.ValueRef{ID: 2, Version: 2})), true)

	sweepRuntimeInputs(context.Background(), store, inputs, holder, nil)

	if _, ok := inputs.ResolveSecret(vr(2)); !ok {
		t.Fatal("the certificate the bundle still serves was dropped before its successor was held")
	}
	if _, ok := inputs.ResolvePlainValue(vr(3)); !ok {
		t.Fatal("a plain value was dropped by a sweep that kept every secret")
	}
	if _, err := os.Stat(filepath.Join(assetDir, "9@1")); !os.IsNotExist(err) {
		t.Fatal("the asset sweep waited for a certificate secret")
	}
}

type certSecretProvider struct {
	mu     sync.Mutex
	values map[apigen.ValueRef]string
	asked  [][]apigen.ValueRef
}

func (p *certSecretProvider) FetchSecrets(_ context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.asked = append(p.asked, append([]apigen.ValueRef(nil), refs...))
	out := make(map[apigen.ValueRef]string)
	for _, ref := range refs {
		value, ok := p.values[ref]
		if !ok {
			return nil, errors.New("not a dependent of the node")
		}
		out[ref] = value
	}
	return out, nil
}

func TestCertSecretFetchTakesEachCertificateTheProjectionNames(t *testing.T) {
	store := newInstances(func(apigen.InstanceStatus, *apigen.DeploymentRecord) {})
	persistence := newMemInputs()
	first, second, refused := apigen.ValueRef{ID: 9, Version: 1}, apigen.ValueRef{ID: 9, Version: 2}, apigen.ValueRef{ID: 12, Version: 1}
	provider := &certSecretProvider{values: map[apigen.ValueRef]string{first: "one", second: "two"}}
	inputs, err := runtimeinputs.NewPersistent(nil, provider, nil, persistence)
	if err != nil {
		t.Fatal(err)
	}
	holder := acmenode.NewHolder()
	holder.Set(heldAttempts(issuedAttempt(1, "app.test", first), issuedAttempt(2, "other.test", refused)), false)
	held := make(chan struct{}, 1)
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() {
		runCertSecretFetch(ctx, store, inputs, holder, netmapstate.NewHolder(), held)
		close(done)
	}()
	defer func() {
		cancel()
		<-done
	}()

	wait := func(ref apigen.ValueRef, want string) {
		t.Helper()
		select {
		case <-held:
		case <-time.After(2 * time.Second):
			t.Fatalf("no arrival was signalled for %s", ref)
		}
		if got, ok := inputs.ResolveSecret(ref); !ok || got != want {
			t.Fatalf("certificate secret %s = %q held=%v, want %q", ref, got, ok, want)
		}
	}
	wait(first, "one")
	if _, ok := inputs.ResolveSecret(refused); ok {
		t.Fatal("a refused certificate secret is held")
	}
	if missing := missingCertSecrets(store, inputs, holder, nil); len(missing) != 1 || missing[0] != refused {
		t.Fatalf("missing = %v, want the refused secret alone: one refusal must not stop the other fetch", missing)
	}

	holder.Set(heldAttempts(issuedAttempt(3, "app.test", second)), true)
	wait(second, "two")
	if _, ok := inputs.ResolveSecret(first); !ok {
		t.Fatal("the fetch of a new certificate dropped the old one")
	}
	reloaded, err := runtimeinputs.NewPersistent(nil, nil, nil, persistence)
	if err != nil {
		t.Fatal(err)
	}
	if got, ok := reloaded.ResolveSecret(second); !ok || got != "two" {
		t.Fatal("a fetched certificate secret is not on disk for the next agent start")
	}
	provider.mu.Lock()
	defer provider.mu.Unlock()
	for _, refs := range provider.asked {
		if len(refs) != 1 {
			t.Fatalf("a fetch asked for %v, want one secret a request", refs)
		}
	}
}

// heldAttempts is attempts as a projection holds them, each at version 1.
func heldAttempts(attempts ...apigen.AcmeIssuanceAttempt) []apigen.NodeAcmeAttempt {
	out := make([]apigen.NodeAcmeAttempt, len(attempts))
	for i := range attempts {
		out[i] = apigen.NodeAcmeAttempt{Attempt: attempts[i], Version: 1}
	}
	return out
}

func TestStoppedDeploymentStillFetchesAndRetainsPublishedCertificate(t *testing.T) {
	store := newInstances(func(apigen.InstanceStatus, *apigen.DeploymentRecord) {})
	withRetentionAssetDir(t)
	ref := vr(2)
	provider := &certSecretProvider{values: map[apigen.ValueRef]string{ref: "certificate"}}
	inputs, err := runtimeinputs.NewPersistent(nil, provider, nil, newMemInputs())
	if err != nil {
		t.Fatal(err)
	}
	cert := apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{
		Secret: &apigen.SecretCertSource{Secret: ref.Secret()},
	}})
	route := apigen.Ingress{Hostname: "host.test", Config: apigen.IngressConfig{
		Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{CertSource: cert}},
	}}
	publication := netmapstate.Ingress{DeploymentID: 16, Routes: []apigen.Ingress{route}}
	nets := netmapstate.NewHolder()
	nets.Set(&netmapstate.Snapshot{NodeNet: &apigen.NodeNet{}, Ingress: []netmapstate.Ingress{publication}})
	acme := acmenode.NewHolder()
	held := make(chan struct{}, 1)
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan struct{})
	go func() {
		defer close(done)
		runCertSecretFetch(ctx, store, inputs, acme, nets, held)
	}()
	defer func() { cancel(); <-done }()
	select {
	case <-held:
	case <-time.After(2 * time.Second):
		t.Fatal("certificate fetch waited for an instance")
	}
	sweepRuntimeInputs(ctx, store, inputs, acme, nets.Get())
	if value, ok := inputs.ResolveSecret(ref); !ok || value != "certificate" {
		t.Fatal("live publication lost its certificate")
	}
	nets.Set(&netmapstate.Snapshot{NodeNet: &apigen.NodeNet{}, Ingress: []netmapstate.Ingress{}})
	sweepRuntimeInputs(ctx, store, inputs, acme, nets.Get())
	if _, ok := inputs.ResolveSecret(ref); ok {
		t.Fatal("withdrawn publication retained its certificate")
	}
}
