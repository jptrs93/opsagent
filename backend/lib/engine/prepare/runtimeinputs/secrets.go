package runtimeinputs

import (
	"context"
	"fmt"
	"log/slog"
	"sort"
	"sync"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/issuedtls"
)

type SecretProvider interface {
	FetchSecrets(ctx context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error)
}

type PlainValueProvider interface {
	FetchPlainValues(ctx context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error)
}

// Persistence durably stores fetched values so a node can resolve them again
// after a restart without reaching their provider. Optional: with no
// Persistence the values live in process memory only, which is what the primary
// wants — it already holds the authoritative copy.
type Persistence interface {
	LoadRuntimeInputs() (secrets, plainValues map[apigen.ValueRef]string, err error)
	StoreRuntimeInputs(secrets, plainValues map[apigen.ValueRef]string) error
	RetainRuntimeInputs(secrets, plainValues map[apigen.ValueRef]struct{}) (int, error)
}

type RuntimeInputs struct {
	assets             AssetProvider
	secrets            SecretProvider
	plainValueProvider PlainValueProvider
	issuedTLS          IssuedTLSProvider
	persistence        Persistence

	mu              sync.RWMutex
	secretValues    map[apigen.ValueRef]string
	plainValues     map[apigen.ValueRef]string
	issuedTLSValues map[uint64]*issuedtls.Value
}

func New(assets AssetProvider, secrets SecretProvider, plainValueProvider PlainValueProvider) *RuntimeInputs {
	return &RuntimeInputs{
		assets:             assets,
		secrets:            secrets,
		plainValueProvider: plainValueProvider,
		secretValues:       make(map[apigen.ValueRef]string),
		plainValues:        make(map[apigen.ValueRef]string),
		issuedTLSValues:    make(map[uint64]*issuedtls.Value),
	}
}

// NewPersistent returns a RuntimeInputs backed by p, preloaded with everything p
// already holds.
//
// On error the returned RuntimeInputs is still usable — it just starts empty and
// refetches — so a caller that only logs the error stays correct.
func NewPersistent(assets AssetProvider, secrets SecretProvider, plainValueProvider PlainValueProvider, p Persistence) (*RuntimeInputs, error) {
	r := New(assets, secrets, plainValueProvider)
	if p == nil {
		return r, nil
	}
	r.persistence = p
	secretValues, plainValues, err := p.LoadRuntimeInputs()
	if err != nil {
		return r, fmt.Errorf("loading persisted runtime inputs: %w", err)
	}
	r.mu.Lock()
	for ref, value := range secretValues {
		r.secretValues[ref] = value
	}
	for ref, value := range plainValues {
		r.plainValues[ref] = value
	}
	r.mu.Unlock()
	if tp, ok := p.(IssuedTLSPersistence); ok {
		issued, err := tp.LoadIssuedTLS()
		if err != nil {
			return r, fmt.Errorf("loading persisted issued TLS: %w", err)
		}
		r.mu.Lock()
		for id, value := range issued {
			r.issuedTLSValues[id] = value
		}
		r.mu.Unlock()
	}
	return r, nil
}

// Retain drops every value, in memory and in persistence, whose ref is absent
// from the keep sets. It returns the number of persisted rows removed.
func (r *RuntimeInputs) Retain(secrets, plainValues map[apigen.ValueRef]struct{}) (int, error) {
	r.mu.Lock()
	for ref := range r.secretValues {
		if _, ok := secrets[ref]; !ok {
			delete(r.secretValues, ref)
		}
	}
	for ref := range r.plainValues {
		if _, ok := plainValues[ref]; !ok {
			delete(r.plainValues, ref)
		}
	}
	r.mu.Unlock()
	if r.persistence == nil {
		return 0, nil
	}
	return r.persistence.RetainRuntimeInputs(secrets, plainValues)
}

func (r *RuntimeInputs) missingRefs(refs []apigen.ValueRef, have map[apigen.ValueRef]string) []apigen.ValueRef {
	r.mu.RLock()
	defer r.mu.RUnlock()
	out := make([]apigen.ValueRef, 0, len(refs))
	for _, ref := range refs {
		if _, ok := have[ref]; !ok {
			out = append(out, ref)
		}
	}
	return out
}

// persist writes through to durable storage, best effort.
//
// The values are already in memory and the deployment can run on them, so a
// local write failure must not fail preparation — it only costs a refetch on the
// next restart, which is exactly the behaviour of a node with no persistence.
func (r *RuntimeInputs) persist(ctx context.Context, secrets, plainValues map[apigen.ValueRef]string) {
	if r.persistence == nil {
		return
	}
	if err := r.persistence.StoreRuntimeInputs(secrets, plainValues); err != nil {
		slog.WarnContext(ctx, "runtimeinputs: persisting values locally failed; they will be refetched after a restart", "err", err)
	}
}

// EnsureSecretsReady makes every secret referenced by cfg resolvable on this
// node, fetching only the refs not already held.
//
// Skipping refs already held is safe because secret values are immutable: a
// (secret id, value version) pair always denotes the same value, and rotation
// mints a new value version that arrives here as a new deployment version. Combined with Persistence this is what
// lets a restarted secondary start its workloads without reaching the primary at
// all.
func (r *RuntimeInputs) EnsureSecretsReady(ctx context.Context, cfg *apigen.DeploymentRecord) error {
	return r.EnsureSecretRefs(ctx, SecretRefs(cfg))
}

// EnsureSecretRefs makes the given secret values resolvable on this node,
// fetching only the refs not already held.
func (r *RuntimeInputs) EnsureSecretRefs(ctx context.Context, refs []apigen.ValueRef) error {
	if len(refs) == 0 {
		return nil
	}
	missing := r.missingRefs(refs, r.secretValues)
	if len(missing) == 0 {
		return nil
	}
	values, err := r.secrets.FetchSecrets(ctx, missing)
	if err != nil {
		return fmt.Errorf("fetching secrets: %w", err)
	}
	for _, ref := range missing {
		if _, ok := values[ref]; !ok {
			return fmt.Errorf("secret provider did not return secret %s", ref)
		}
	}
	fetched := make(map[apigen.ValueRef]string, len(missing))
	r.mu.Lock()
	for _, ref := range missing {
		r.secretValues[ref] = values[ref]
		fetched[ref] = values[ref]
	}
	r.mu.Unlock()
	r.persist(ctx, fetched, nil)
	return nil
}

func (r *RuntimeInputs) EnsureReady(ctx context.Context, cfg *apigen.DeploymentRecord) error {
	if err := r.EnsureAssetsReady(ctx, cfg); err != nil {
		return err
	}
	if err := r.EnsureSecretsReady(ctx, cfg); err != nil {
		return err
	}
	if err := r.EnsurePlainValuesReady(ctx, cfg); err != nil {
		return err
	}
	return r.EnsureIssuedTLSReady(ctx, cfg)
}

// EnsurePlainValuesReady is EnsureSecretsReady for plain values, which share
// the same immutable-versioned row model.
func (r *RuntimeInputs) EnsurePlainValuesReady(ctx context.Context, cfg *apigen.DeploymentRecord) error {
	refs := PlainValueRefs(cfg)
	if len(refs) == 0 {
		return nil
	}
	missing := r.missingRefs(refs, r.plainValues)
	if len(missing) == 0 {
		return nil
	}
	values, err := r.plainValueProvider.FetchPlainValues(ctx, missing)
	if err != nil {
		return fmt.Errorf("fetching plain values: %w", err)
	}
	for _, ref := range missing {
		if _, ok := values[ref]; !ok {
			return fmt.Errorf("plain value provider did not return plain value %s", ref)
		}
	}
	fetched := make(map[apigen.ValueRef]string, len(missing))
	r.mu.Lock()
	for _, ref := range missing {
		r.plainValues[ref] = values[ref]
		fetched[ref] = values[ref]
	}
	r.mu.Unlock()
	r.persist(ctx, nil, fetched)
	return nil
}

func (r *RuntimeInputs) ResolveSecret(ref apigen.ValueRef) (string, bool) {
	r.mu.RLock()
	defer r.mu.RUnlock()
	value, ok := r.secretValues[ref]
	return value, ok
}

func (r *RuntimeInputs) ResolvePlainValue(ref apigen.ValueRef) (string, bool) {
	r.mu.RLock()
	defer r.mu.RUnlock()
	value, ok := r.plainValues[ref]
	return value, ok
}

func SecretRefs(cfg *apigen.DeploymentRecord) []apigen.ValueRef {
	if cfg == nil {
		return nil
	}
	seen := map[apigen.ValueRef]bool{}
	if container := cfg.Deployment.Spec.Container(); container != nil {
		for _, item := range container.Runtime.EnvVars {
			if item.Value.Secret == nil || !item.Value.Secret.Secret.Valid() {
				continue
			}
			seen[item.Value.Secret.Secret.Ref()] = true
		}
	}
	for _, route := range cfg.Deployment.Spec.Networking.Ingress {
		https := route.Config.Value.Https
		if https == nil || !https.CertSource.Present {
			continue
		}
		if secret := https.CertSource.Value.Value.Secret; secret != nil && secret.Secret.Valid() {
			seen[secret.Secret.Ref()] = true
		}
	}
	return sortedRefs(seen)
}

func PlainValueRefs(cfg *apigen.DeploymentRecord) []apigen.ValueRef {
	if cfg == nil {
		return nil
	}
	container := cfg.Deployment.Spec.Container()
	if container == nil {
		return nil
	}
	seen := map[apigen.ValueRef]bool{}
	for _, item := range container.Runtime.EnvVars {
		if item.Value.PlainValue == nil || !item.Value.PlainValue.PlainValue.Valid() {
			continue
		}
		seen[item.Value.PlainValue.PlainValue.Ref()] = true
	}
	return sortedRefs(seen)
}

func sortedRefs(seen map[apigen.ValueRef]bool) []apigen.ValueRef {
	refs := make([]apigen.ValueRef, 0, len(seen))
	for ref := range seen {
		refs = append(refs, ref)
	}
	sort.Slice(refs, func(i, j int) bool { return refs[i].Less(refs[j]) })
	return refs
}
