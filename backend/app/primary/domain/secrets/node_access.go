package secrets

import (
	"context"
	"fmt"
	"sync/atomic"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// NodeRefs lists the secrets that are dependents of a node's projection: the
// secrets of the deployments assigned to the node, and the certificate of the
// last issued attempt of each hostname the node publishes. It is the one
// check of the path by which a secret reaches a node, for a worker and for
// the primary's own node. The space of a secret plays no part.
func NodeRefs(ctx context.Context, store *state.Service, nodeID uint64) (map[apigen.ValueRef]struct{}, error) {
	refs := map[apigen.ValueRef]struct{}{}
	snapshot := store.FetchScheduledSnapshot(func(s apigen.InstanceState) bool { return s.Instance.NodeID == nodeID })
	for i := range snapshot {
		for _, ref := range runtimeinputs.SecretRefs(&snapshot[i].Config) {
			refs[ref] = struct{}{}
		}
	}
	var hostnames []string
	store.View(func() { hostnames = store.Projection().AcmeHostnames(nodeID) })
	if len(hostnames) == 0 {
		return refs, nil
	}
	attempts, err := store.Queries().ListAcmeIssuanceAttempts(ctx)
	if err != nil {
		return nil, err
	}
	issued := map[string]apigen.ValueRef{}
	for _, row := range attempts {
		if row.Value.State == apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED {
			issued[row.Value.Hostname] = row.Value.Certificate.Value.Secret.Ref()
		}
	}
	for _, hostname := range hostnames {
		if ref, ok := issued[hostname]; ok {
			refs[ref] = struct{}{}
		}
	}
	return refs, nil
}

// ResolveForNode decrypts the secrets a node asks for. Every reference must
// be a dependent of the node's projection.
func (m *Manager) ResolveForNode(ctx context.Context, nodeID uint64, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	allowed, err := NodeRefs(ctx, m.store, nodeID)
	if err != nil {
		return nil, err
	}
	for _, ref := range refs {
		if _, ok := allowed[ref]; !ok {
			return nil, fmt.Errorf("%w: %s", ErrNotNodeDependent, ref)
		}
	}
	return m.resolveMany(refs)
}

// NodeProvider gives the primary's own node its secrets through the check
// every node passes.
type NodeProvider struct {
	Secrets *Manager
	NodeID  atomic.Uint64
}

func (p *NodeProvider) FetchSecrets(ctx context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	return p.Secrets.ResolveForNode(ctx, p.NodeID.Load(), refs)
}

// ResolveSecret gives the primary's own proxy a certificate secret. It
// reports false while the store is locked.
func (p *NodeProvider) ResolveSecret(ref apigen.ValueRef) (string, bool) {
	values, err := p.FetchSecrets(context.Background(), []apigen.ValueRef{ref})
	if err != nil {
		return "", false
	}
	value, ok := values[ref]
	return value, ok
}
