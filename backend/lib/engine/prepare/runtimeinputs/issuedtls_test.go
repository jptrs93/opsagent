package runtimeinputs

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/issuedtls"
)

type countingIssuedTLSProvider struct {
	calls int
	err   error
	life  time.Duration
}

func (p *countingIssuedTLSProvider) FetchIssuedTLS(context.Context, *apigen.DeploymentRecord) (*issuedtls.Value, error) {
	p.calls++
	if p.err != nil {
		return nil, p.err
	}
	life := p.life
	if life == 0 {
		life = time.Hour
	}
	serial := []byte{byte(p.calls)}
	return &issuedtls.Value{CertPEM: serial, KeyPEM: serial, CACertPEM: []byte("ca"), IssuedAt: time.Now(), NotAfter: time.Now().Add(life)}, nil
}

type issuedTLSPersistence struct {
	*fakePersistence
	issued map[uint64]*issuedtls.Value
}

func (p *issuedTLSPersistence) LoadIssuedTLS() (map[uint64]*issuedtls.Value, error) {
	return p.issued, nil
}

func (p *issuedTLSPersistence) StoreIssuedTLS(values map[uint64]*issuedtls.Value) error {
	for id, value := range values {
		p.issued[id] = value
	}
	return nil
}

func (p *issuedTLSPersistence) RetainIssuedTLS(map[uint64]struct{}) (int, error) { return 0, nil }

func issuedTLSDeployment(version uint32, extraNames ...string) *apigen.DeploymentRecord {
	return &apigen.DeploymentRecord{
		Deployment: apigen.Deployment{
			ID: 7, SpaceID: 2, Name: "api",
			Scheduling: apigen.DedicatedScheduling(true, 1),
			Spec: apigen.DeploymentSpec{
				Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
					Runtime: apigen.ContainerRuntime{IssuedTlsMount: apigen.Some(apigen.IssuedTLSMount{ContainerPath: "/tls", ExtraNames: extraNames})},
				}}},
				Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL},
			},
		},
		Metadata: apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: version}},
	}
}

func heldSerial(t *testing.T, r *RuntimeInputs) byte {
	t.Helper()
	value, ok := r.ResolveIssuedTLS(7)
	if !ok {
		t.Fatal("no issued TLS value is held")
	}
	return value.CertPEM[0]
}

func TestIssuedTLSIsReusedForTheSameDeploymentVersion(t *testing.T) {
	provider := &countingIssuedTLSProvider{}
	r := New(nil, nil, nil)
	r.SetIssuedTLSProvider(provider)
	for range 3 {
		if err := r.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(4)); err != nil {
			t.Fatal(err)
		}
	}
	if provider.calls != 1 || heldSerial(t, r) != 1 {
		t.Fatalf("issued %d times for one deployment version, want 1", provider.calls)
	}
}

func TestIssuedTLSIsIssuedAgainForEachDeploymentVersion(t *testing.T) {
	restarted := issuedTLSDeployment(2)
	restarted.Deployment.Scheduling.RestartGeneration++
	renamed := issuedTLSDeployment(2)
	renamed.Deployment.Name = "api-2"
	caOnly := issuedTLSDeployment(2)
	caOnly.Deployment.Spec.Container().Runtime.IssuedTlsMount.Value.CaOnly = true
	for name, next := range map[string]*apigen.DeploymentRecord{
		"a restart":          restarted,
		"an extra name":      issuedTLSDeployment(2, "db.internal"),
		"the name":           renamed,
		"the ca_only switch": caOnly,
	} {
		provider := &countingIssuedTLSProvider{}
		r := New(nil, nil, nil)
		r.SetIssuedTLSProvider(provider)
		if err := r.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(1)); err != nil {
			t.Fatal(err)
		}
		if err := r.EnsureIssuedTLSReady(context.Background(), next); err != nil {
			t.Fatal(err)
		}
		if provider.calls != 2 || heldSerial(t, r) != 2 {
			t.Errorf("%s made a new version and the certificate was issued %d times, want 2", name, provider.calls)
		}
		if err := r.EnsureIssuedTLSReady(context.Background(), next); err != nil {
			t.Fatal(err)
		}
		if provider.calls != 2 {
			t.Errorf("%s: the new certificate was not reused", name)
		}
	}
}

func TestIssuedTLSIsIssuedAgainWhenTheMountIsRemovedAndRestored(t *testing.T) {
	provider := &countingIssuedTLSProvider{}
	r := New(nil, nil, nil)
	r.SetIssuedTLSProvider(provider)
	ctx := context.Background()
	if err := r.EnsureIssuedTLSReady(ctx, issuedTLSDeployment(1, "db.internal")); err != nil {
		t.Fatal(err)
	}
	removed := issuedTLSDeployment(2)
	removed.Deployment.Spec.Container().Runtime.IssuedTlsMount = apigen.Maybe[apigen.IssuedTLSMount]{}
	if err := r.EnsureIssuedTLSReady(ctx, removed); err != nil {
		t.Fatal(err)
	}
	if provider.calls != 1 {
		t.Fatalf("a version with no mount was issued a certificate: %d calls", provider.calls)
	}
	if err := r.EnsureIssuedTLSReady(ctx, issuedTLSDeployment(3, "db.internal")); err != nil {
		t.Fatal(err)
	}
	if provider.calls != 2 || heldSerial(t, r) != 2 {
		t.Fatalf("the restored mount was issued %d times in all, want 2", provider.calls)
	}
}

func TestIssuedTLSIsIssuedAgainOnceItHasExpired(t *testing.T) {
	provider := &countingIssuedTLSProvider{life: -time.Minute}
	r := New(nil, nil, nil)
	r.SetIssuedTLSProvider(provider)
	for range 2 {
		if err := r.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(1)); err != nil {
			t.Fatal(err)
		}
	}
	if provider.calls != 2 {
		t.Fatalf("an expired certificate was issued %d times, want 2", provider.calls)
	}
}

func TestIssuedTLSKeepsAValidValueWhenTheProviderFails(t *testing.T) {
	provider := &countingIssuedTLSProvider{}
	r := New(nil, nil, nil)
	r.SetIssuedTLSProvider(provider)
	if err := r.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(1)); err != nil {
		t.Fatal(err)
	}
	provider.err = errors.New("primary unavailable")
	if err := r.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(2, "db.internal")); err != nil {
		t.Fatalf("a valid held certificate did not cover a failed fetch: %v", err)
	}
	if heldSerial(t, r) != 1 {
		t.Fatal("the held certificate was replaced by a failed fetch")
	}
	provider.err = nil
	if err := r.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(2, "db.internal")); err != nil {
		t.Fatal(err)
	}
	if heldSerial(t, r) != 3 {
		t.Fatal("the new version was not issued once the provider answered")
	}
}

func TestPersistedIssuedTLSIsReusedAfterAProcessRestart(t *testing.T) {
	store := &issuedTLSPersistence{fakePersistence: newFakePersistence(), issued: map[uint64]*issuedtls.Value{}}
	provider := &countingIssuedTLSProvider{}
	first, err := NewPersistent(nil, nil, nil, store)
	if err != nil {
		t.Fatal(err)
	}
	first.SetIssuedTLSProvider(provider)
	if err := first.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(1)); err != nil {
		t.Fatal(err)
	}

	second, err := NewPersistent(nil, nil, nil, store)
	if err != nil {
		t.Fatal(err)
	}
	second.SetIssuedTLSProvider(provider)
	if err := second.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(1)); err != nil {
		t.Fatal(err)
	}
	if provider.calls != 1 {
		t.Fatalf("issued %d times across a process restart, want 1", provider.calls)
	}

	store.issued[7].Version = 0
	third, err := NewPersistent(nil, nil, nil, store)
	if err != nil {
		t.Fatal(err)
	}
	third.SetIssuedTLSProvider(provider)
	if err := third.EnsureIssuedTLSReady(context.Background(), issuedTLSDeployment(1)); err != nil {
		t.Fatal(err)
	}
	if provider.calls != 2 {
		t.Fatalf("a value of another version was issued %d times, want 2", provider.calls)
	}
}
