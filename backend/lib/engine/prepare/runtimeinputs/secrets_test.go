package runtimeinputs

import (
	"context"
	"reflect"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type fakeSecretProvider struct {
	refs   []apigen.ValueRef
	values map[apigen.ValueRef]string
}

type fakePlainValueProvider struct {
	refs   []apigen.ValueRef
	values map[apigen.ValueRef]string
}

func (f *fakeSecretProvider) FetchSecrets(ctx context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	f.refs = append([]apigen.ValueRef(nil), refs...)
	if f.values != nil {
		return f.values, nil
	}
	values := make(map[apigen.ValueRef]string, len(refs))
	for _, ref := range refs {
		values[ref] = "value"
	}
	return values, nil
}

func (f *fakePlainValueProvider) FetchPlainValues(ctx context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	f.refs = append([]apigen.ValueRef(nil), refs...)
	if f.values != nil {
		return f.values, nil
	}
	values := make(map[apigen.ValueRef]string, len(refs))
	for _, ref := range refs {
		values[ref] = "value"
	}
	return values, nil
}

func TestSecretRefsFindsUniqueSortedEnvRefs(t *testing.T) {
	dep := containerDeployment(apigen.ContainerRuntime{EnvVars: map[string]apigen.EnvVar{"DB": secretEnv(6, 1), "MIX": plainValueEnv(3, 1), "TOKEN": secretEnv(2, 1), "DUP": secretEnv(6, 1)}})

	want := []apigen.ValueRef{vr(2), vr(6)}
	if got := SecretRefs(dep); !reflect.DeepEqual(got, want) {
		t.Fatalf("SecretRefs() = %#v; want %#v", got, want)
	}
}

func TestPlainValueRefsFindsUniqueSortedEnvRefs(t *testing.T) {
	dep := containerDeployment(apigen.ContainerRuntime{EnvVars: map[string]apigen.EnvVar{"URL": plainValueEnv(18, 1), "DUP": plainValueEnv(18, 1), "OTHER": plainValueEnv(2, 1), "SECRET": secretEnv(9, 1)}})

	want := []apigen.ValueRef{vr(2), vr(18)}
	if got := PlainValueRefs(dep); !reflect.DeepEqual(got, want) {
		t.Fatalf("PlainValueRefs() = %#v; want %#v", got, want)
	}
}

func TestRequiredAssetRefsIncludesExplicitAndEnvAssets(t *testing.T) {
	dep := containerDeployment(apigen.ContainerRuntime{AssetMounts: []apigen.AssetMount{{Asset: vr(8).Asset(), Permission: apigen.FilePermission_FILE_PERMISSION_READ_EXECUTE}}, EnvVars: map[string]apigen.EnvVar{"APP_CONFIG": assetEnv("implicit.conf", 12, 1), "PLAIN": literalEnv("value")}})

	refs := RequiredAssetRefs(dep)
	if len(refs) != 2 {
		t.Fatalf("refs len = %d; want 2", len(refs))
	}
	if refs[0].Ref != vr(8) || refs[0].Label != "asset mount 8@1" || !refs[0].Executable {
		t.Fatalf("refs[0] = %+v", refs[0])
	}
	if refs[1].Ref != vr(12) || refs[1].Label != `asset env var "APP_CONFIG"` || refs[1].Executable {
		t.Fatalf("refs[1] = %+v", refs[1])
	}
}

func TestAssetCachePathWithModeUsesSeparateExecutablePath(t *testing.T) {
	readonly := AssetCachePathWithMode(vr(8), false)
	executable := AssetCachePathWithMode(vr(8), true)
	if readonly == executable {
		t.Fatalf("readonly and executable cache paths match: %q", readonly)
	}
	if AssetCacheMode(false) != 0o644 {
		t.Fatalf("readonly cache mode = %o", AssetCacheMode(false))
	}
	if AssetCacheMode(true) != 0o755 {
		t.Fatalf("executable cache mode = %o", AssetCacheMode(true))
	}
}

func TestEnsureSecretsReadyFetchesBatch(t *testing.T) {
	fake := &fakeSecretProvider{}
	inputs := New(nil, fake, nil)

	dep := containerDeployment(apigen.ContainerRuntime{EnvVars: map[string]apigen.EnvVar{"A": secretEnv(1, 1), "B": secretEnv(2, 1)}})

	if err := inputs.EnsureSecretsReady(context.Background(), dep); err != nil {
		t.Fatalf("EnsureSecretsReady: %v", err)
	}
	want := []apigen.ValueRef{vr(1), vr(2)}
	if !reflect.DeepEqual(fake.refs, want) {
		t.Fatalf("fetched refs = %#v; want %#v", fake.refs, want)
	}
	if value, ok := inputs.ResolveSecret(vr(2)); !ok || value != "value" {
		t.Fatalf("ResolveSecret(2) = %q, %t; want value, true", value, ok)
	}
}

func TestEnsurePlainValuesReadyFetchesBatch(t *testing.T) {
	fake := &fakePlainValueProvider{}
	inputs := New(nil, nil, fake)

	dep := containerDeployment(apigen.ContainerRuntime{EnvVars: map[string]apigen.EnvVar{"A": plainValueEnv(1, 1), "B": plainValueEnv(2, 1)}})

	if err := inputs.EnsurePlainValuesReady(context.Background(), dep); err != nil {
		t.Fatalf("EnsurePlainValuesReady: %v", err)
	}
	want := []apigen.ValueRef{vr(1), vr(2)}
	if !reflect.DeepEqual(fake.refs, want) {
		t.Fatalf("fetched refs = %#v; want %#v", fake.refs, want)
	}
	if value, ok := inputs.ResolvePlainValue(vr(2)); !ok || value != "value" {
		t.Fatalf("ResolvePlainValue(2) = %q, %t; want value, true", value, ok)
	}
}

func TestEnsureSecretsReadyDoesNotCacheIncompleteBatch(t *testing.T) {
	fake := &fakeSecretProvider{values: map[apigen.ValueRef]string{vr(1): "one"}}
	inputs := New(nil, fake, nil)
	dep := containerDeployment(apigen.ContainerRuntime{EnvVars: map[string]apigen.EnvVar{"A": secretEnv(1, 1), "B": secretEnv(2, 1)}})

	if err := inputs.EnsureSecretsReady(context.Background(), dep); err == nil {
		t.Fatal("expected incomplete secret batch to fail")
	}
	if _, ok := inputs.ResolveSecret(vr(1)); ok {
		t.Fatal("incomplete secret batch was cached")
	}
}

// fakePersistence records what was written so tests can assert the durable side
// independently of the in-memory maps.
type fakePersistence struct {
	secrets     map[apigen.ValueRef]string
	plainValues map[apigen.ValueRef]string
	loadErr     error
}

func newFakePersistence() *fakePersistence {
	return &fakePersistence{secrets: map[apigen.ValueRef]string{}, plainValues: map[apigen.ValueRef]string{}}
}

func (f *fakePersistence) LoadRuntimeInputs() (map[apigen.ValueRef]string, map[apigen.ValueRef]string, error) {
	if f.loadErr != nil {
		return nil, nil, f.loadErr
	}
	secrets := map[apigen.ValueRef]string{}
	plainValues := map[apigen.ValueRef]string{}
	for ref, v := range f.secrets {
		secrets[ref] = v
	}
	for ref, v := range f.plainValues {
		plainValues[ref] = v
	}
	return secrets, plainValues, nil
}

func (f *fakePersistence) StoreRuntimeInputs(secrets, plainValues map[apigen.ValueRef]string) error {
	for ref, v := range secrets {
		f.secrets[ref] = v
	}
	for ref, v := range plainValues {
		f.plainValues[ref] = v
	}
	return nil
}

func (f *fakePersistence) RetainRuntimeInputs(secrets, plainValues map[apigen.ValueRef]struct{}) (int, error) {
	removed := 0
	for ref := range f.secrets {
		if _, ok := secrets[ref]; !ok {
			delete(f.secrets, ref)
			removed++
		}
	}
	for ref := range f.plainValues {
		if _, ok := plainValues[ref]; !ok {
			delete(f.plainValues, ref)
			removed++
		}
	}
	return removed, nil
}

func secretRefDeployment(refs ...apigen.ValueRef) *apigen.DeploymentRecord {
	env := map[string]apigen.EnvVar{}
	for i, ref := range refs {
		env[string(rune('A'+i))] = secretEnv(ref.ID, ref.Version)
	}
	return containerDeployment(apigen.ContainerRuntime{EnvVars: env})
}

// The whole point of persisting runtime inputs: a restarted secondary resolves
// everything its workloads need without a single call to the primary, so it can
// cold-start while the primary is down.
func TestPersistedInputsMakeRestartNotContactTheProvider(t *testing.T) {
	persistence := newFakePersistence()
	fake := &fakeSecretProvider{}
	inputs, err := NewPersistent(nil, fake, nil, persistence)
	if err != nil {
		t.Fatalf("NewPersistent: %v", err)
	}
	dep := secretRefDeployment(vr(1), vr(2))
	if err := inputs.EnsureSecretsReady(context.Background(), dep); err != nil {
		t.Fatalf("EnsureSecretsReady: %v", err)
	}
	if len(persistence.secrets) != 2 {
		t.Fatalf("persisted secrets = %v, want 2 entries", persistence.secrets)
	}

	// Restart: a fresh RuntimeInputs over the same durable store, with a provider
	// that fails every call the way an unreachable primary would.
	restarted, err := NewPersistent(nil, &failingSecretProvider{t: t}, nil, persistence)
	if err != nil {
		t.Fatalf("NewPersistent after restart: %v", err)
	}
	if err := restarted.EnsureSecretsReady(context.Background(), dep); err != nil {
		t.Fatalf("EnsureSecretsReady after restart: %v", err)
	}
	if value, ok := restarted.ResolveSecret(vr(2)); !ok || value != "value" {
		t.Fatalf("ResolveSecret(2) after restart = %q, %t", value, ok)
	}
}

// failingSecretProvider fails the test if it is called at all.
type failingSecretProvider struct{ t *testing.T }

func (f *failingSecretProvider) FetchSecrets(context.Context, []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	f.t.Error("provider was contacted although every id was already held locally")
	return nil, context.Canceled
}

// Only the refs not already held are requested, so a partially-cached config
// costs one narrow fetch rather than a full refetch. Another value version of a
// held secret is a different ref and is fetched.
func TestEnsureSecretsReadyFetchesOnlyMissingRefs(t *testing.T) {
	persistence := newFakePersistence()
	persistence.secrets[vr(1)] = "cached"
	fake := &fakeSecretProvider{}
	inputs, err := NewPersistent(nil, fake, nil, persistence)
	if err != nil {
		t.Fatalf("NewPersistent: %v", err)
	}

	next := apigen.ValueRef{ID: 1, Version: 2}
	if err := inputs.EnsureSecretsReady(context.Background(), secretRefDeployment(vr(1), next, vr(2))); err != nil {
		t.Fatalf("EnsureSecretsReady: %v", err)
	}
	if want := []apigen.ValueRef{next, vr(2)}; !reflect.DeepEqual(fake.refs, want) {
		t.Fatalf("fetched refs = %#v, want %#v", fake.refs, want)
	}
	if value, ok := inputs.ResolveSecret(vr(1)); !ok || value != "cached" {
		t.Fatalf("ResolveSecret(1) = %q, %t; want cached, true", value, ok)
	}
}

// A load failure must leave a usable, empty RuntimeInputs rather than a nil one,
// so the caller can log and carry on with the pre-persistence behaviour.
func TestNewPersistentStaysUsableWhenLoadFails(t *testing.T) {
	persistence := newFakePersistence()
	persistence.loadErr = context.DeadlineExceeded
	fake := &fakeSecretProvider{}

	inputs, err := NewPersistent(nil, fake, nil, persistence)
	if err == nil {
		t.Fatal("expected NewPersistent to report the load failure")
	}
	if inputs == nil {
		t.Fatal("NewPersistent returned no RuntimeInputs to fall back on")
	}
	if err := inputs.EnsureSecretsReady(context.Background(), secretRefDeployment(vr(1))); err != nil {
		t.Fatalf("EnsureSecretsReady: %v", err)
	}
	if !reflect.DeepEqual(fake.refs, []apigen.ValueRef{vr(1)}) {
		t.Fatalf("fetched refs = %#v, want [1@1]", fake.refs)
	}
}

func TestRetainDropsUnreferencedValuesFromMemoryAndPersistence(t *testing.T) {
	persistence := newFakePersistence()
	inputs, err := NewPersistent(nil, &fakeSecretProvider{}, &fakePlainValueProvider{}, persistence)
	if err != nil {
		t.Fatalf("NewPersistent: %v", err)
	}
	if err := inputs.EnsureSecretsReady(context.Background(), secretRefDeployment(vr(1), vr(2))); err != nil {
		t.Fatalf("EnsureSecretsReady: %v", err)
	}

	if _, err := inputs.Retain(map[apigen.ValueRef]struct{}{vr(1): {}}, map[apigen.ValueRef]struct{}{}); err != nil {
		t.Fatalf("Retain: %v", err)
	}
	if _, ok := inputs.ResolveSecret(vr(2)); ok {
		t.Fatal("unreferenced secret still resolvable in memory")
	}
	if _, ok := persistence.secrets[vr(2)]; ok {
		t.Fatal("unreferenced secret still persisted")
	}
	if _, ok := inputs.ResolveSecret(vr(1)); !ok {
		t.Fatal("referenced secret was dropped")
	}
}

func vr(id uint64) apigen.ValueRef { return apigen.ValueRef{ID: id, Version: 1} }

func secretEnv(id uint64, version uint32) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: apigen.SecretRef{SecretID: id, Version: version}}}}
}

func plainValueEnv(id uint64, version uint32) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{PlainValue: &apigen.PlainValueEnv{PlainValue: apigen.PlainValueRef{PlainValueID: id, Version: version}}}}
}

func assetEnv(key string, id uint64, version uint32) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{Asset: &apigen.AssetEnv{Key: key, Asset: apigen.AssetRef{AssetID: id, Version: version}}}}
}

func literalEnv(value string) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{Literal: &apigen.LiteralEnv{Value: value}}}
}

func containerDeployment(runtime apigen.ContainerRuntime) *apigen.DeploymentRecord {
	return &apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: apigen.DeploymentSpec{Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{Runtime: runtime}}}}}}
}

func TestSecretRefsIncludesIngressCertificateSecrets(t *testing.T) {
	dep := containerDeployment(apigen.ContainerRuntime{EnvVars: map[string]apigen.EnvVar{"TOKEN": secretEnv(4, 2)}})
	dep.Deployment.Spec.Networking.Ingress = []apigen.Ingress{
		{Hostname: "acme.example", Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{ContainerPort: 8080, CertSource: apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Acme: &apigen.AcmeCertSource{Challenge: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01}}})}}}},
		{Hostname: "pinned.example", Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{ContainerPort: 8080, CertSource: apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Secret: &apigen.SecretCertSource{Secret: apigen.SecretRef{SecretID: 9, Version: 3}}}})}}}},
		{Hostname: "raw.example", Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{TlsPassthrough: &apigen.TlsPassthroughConfig{ContainerPort: 8443}}}},
	}
	want := []apigen.ValueRef{{ID: 4, Version: 2}, {ID: 9, Version: 3}}
	if got := SecretRefs(dep); !reflect.DeepEqual(got, want) {
		t.Fatalf("SecretRefs() = %#v; want %#v", got, want)
	}
}
