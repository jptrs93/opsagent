package webuihandler

import (
	"fmt"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// writtenMutation returns the first create or update of a type in a
// receipt. A receipt's meta is stamped from the rows, so it must be present.
func writtenMutation(u *apigen.CoreWriteUpdate, t apigen.CoreEntityType) *apigen.CoreMutation {
	if u == nil {
		return nil
	}
	for i := range u.Mutations {
		m := &u.Mutations[i]
		if m.Value.Delete != nil || m.Type() != t {
			continue
		}
		if m.Meta() == nil || m.Meta().CreatedTime == 0 {
			panic(fmt.Sprintf("receipt for %v %d carries no meta: %+v", t, m.EntityID(), m))
		}
		return m
	}
	return nil
}

func writtenVerb(m *apigen.CoreMutation) apigen.AuthzVerb {
	return m.Kind()
}

func deploymentOf(u *apigen.CoreWriteUpdate) *apigen.DeploymentRecord {
	m := writtenMutation(u, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
	if m == nil || m.Entity().Value.Deployment == nil {
		return nil
	}
	d, meta := *m.Entity().Value.Deployment, *m.Meta()
	d.ID = m.EntityID()
	return &apigen.DeploymentRecord{Deployment: d, Meta: meta}
}

func secretOf(u *apigen.CoreWriteUpdate) *pq.SecretEvent {
	m := writtenMutation(u, apigen.CoreEntityType_CORE_ENTITY_SECRET)
	if m == nil || m.Entity().Value.Secret == nil {
		return nil
	}
	s, meta := *m.Entity().Value.Secret, m.Meta()
	return &pq.SecretEvent{SecretID: m.EntityID(), Seq: u.Seq, Author: u.Actor, CreatedTime: meta.CreatedTime, EventTime: u.Time, ValueVersion: meta.ValueVersion, Value: s}
}

func configOf(u *apigen.CoreWriteUpdate) *pq.PlainValueEvent {
	m := writtenMutation(u, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
	if m == nil || m.Entity().Value.PlainValue == nil {
		return nil
	}
	c, meta := *m.Entity().Value.PlainValue, m.Meta()
	return &pq.PlainValueEvent{PlainValueID: m.EntityID(), Seq: u.Seq, Author: u.Actor, CreatedTime: meta.CreatedTime, EventTime: u.Time, ValueVersion: meta.ValueVersion, Value: c}
}

func assetOf(u *apigen.CoreWriteUpdate) *pq.AssetEvent {
	m := writtenMutation(u, apigen.CoreEntityType_CORE_ENTITY_ASSET)
	if m == nil || m.Entity().Value.Asset == nil {
		return nil
	}
	a, meta := *m.Entity().Value.Asset, m.Meta()
	return &pq.AssetEvent{AssetID: m.EntityID(), Seq: u.Seq, Author: u.Actor, CreatedTime: meta.CreatedTime, EventTime: u.Time, ValueVersion: meta.ValueVersion, Value: a}
}

func nodeOf(u *apigen.CoreWriteUpdate) *pq.NodeEvent {
	m := writtenMutation(u, apigen.CoreEntityType_CORE_ENTITY_NODE)
	if m == nil || m.Entity().Value.Node == nil {
		return nil
	}
	n := *m.Entity().Value.Node
	return &pq.NodeEvent{NodeID: m.EntityID(), Seq: u.Seq, Author: u.Actor, CreatedTime: m.Meta().CreatedTime, EventTime: u.Time, Value: n}
}

func networkPolicyOf(u *apigen.CoreWriteUpdate) *pq.NetworkPolicyEvent {
	m := writtenMutation(u, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
	if m == nil || m.Entity().Value.NetworkPolicy == nil {
		return nil
	}
	p := *m.Entity().Value.NetworkPolicy
	return &pq.NetworkPolicyEvent{NetworkPolicyID: m.EntityID(), Seq: u.Seq, Author: u.Actor, CreatedTime: m.Meta().CreatedTime, EventTime: u.Time, Value: p}
}

func grantTemplateOf(u *apigen.CoreWriteUpdate) *apigen.AuthzGrantTemplate {
	m := writtenMutation(u, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
	if m == nil {
		return nil
	}
	return m.Entity().Value.AuthzGrantTemplate
}

func grantOf(u *apigen.CoreWriteUpdate) *apigen.AuthzGrant {
	m := writtenMutation(u, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
	if m == nil {
		return nil
	}
	return m.Entity().Value.AuthzGrant
}

func (h *Handler) deploymentsCreate(ctx apigen.Context, req *apigen.DeploymentCreateRequest) (*apigen.DeploymentRecord, error) {
	u, err := h.PostV1DeploymentsCreate(ctx, req)
	if err != nil {
		return nil, err
	}
	return deploymentOf(u), nil
}

func (h *Handler) deploymentsUpdate(ctx apigen.Context, req *apigen.DeploymentUpdateRequest) (*apigen.DeploymentRecord, error) {
	u, err := h.PostV1DeploymentsUpdate(ctx, req)
	if err != nil {
		return nil, err
	}
	return deploymentOf(u), nil
}

func (h *Handler) deploymentsMove(ctx apigen.Context, req *apigen.DeploymentMoveRequest) (*apigen.DeploymentRecord, error) {
	u, err := h.PostV1DeploymentsMove(ctx, req)
	if err != nil {
		return nil, err
	}
	return deploymentOf(u), nil
}

// moveRefusals is what a move preview refuses, as the ids each refusal code
// names.
func moveRefusals(t *testing.T, h *Handler, ctx apigen.Context, entityType apigen.CoreEntityType, id, spaceID uint64) map[string][]uint64 {
	t.Helper()
	preview, err := h.PostV1MovesPreview(ctx, &apigen.MovePreviewRequest{EntityType: entityType, EntityID: id, SpaceID: spaceID})
	if err != nil {
		t.Fatalf("move preview: %v", err)
	}
	out := map[string][]uint64{}
	for _, refusal := range preview.Refusals {
		ids := []uint64{}
		for _, entity := range refusal.Entities {
			ids = append(ids, entity.EntityID)
		}
		out[refusal.Code] = ids
	}
	return out
}

// moveReferrers is the referrer list a move must carry, as the preview
// answers it.
func moveReferrers(t *testing.T, h *Handler, ctx apigen.Context, entityType apigen.CoreEntityType, id, spaceID uint64) ([]apigen.DeploymentExpectedSeq, []apigen.NetworkPolicyExpectedSeq) {
	t.Helper()
	preview, err := h.PostV1MovesPreview(ctx, &apigen.MovePreviewRequest{EntityType: entityType, EntityID: id, SpaceID: spaceID})
	if err != nil {
		t.Fatalf("move preview: %v", err)
	}
	return preview.ReferencingDeployments, preview.ReferencingNetworkPolicies
}

func (h *Handler) nodesRename(ctx apigen.Context, req *apigen.NodeRenameRequest) (*pq.NodeEvent, error) {
	u, err := h.PostV1NodesRename(ctx, req)
	if err != nil {
		return nil, err
	}
	return nodeOf(u), nil
}

func (h *Handler) nodesDrain(ctx apigen.Context, req *apigen.NodeDrainRequest) (*pq.NodeEvent, error) {
	u, err := h.PostV1NodesDrain(ctx, req)
	if err != nil {
		return nil, err
	}
	return nodeOf(u), nil
}

func (h *Handler) nodesEvict(ctx apigen.Context, req *apigen.NodeEvictRequest) (*pq.NodeEvent, error) {
	u, err := h.PostV1NodesEvict(ctx, req)
	if err != nil {
		return nil, err
	}
	return nodeOf(u), nil
}

func (h *Handler) networkPoliciesCreate(ctx apigen.Context, req *apigen.NetworkPolicyCreateRequest) (*pq.NetworkPolicyEvent, error) {
	u, err := h.PostV1NetworkPoliciesCreate(ctx, req)
	if err != nil {
		return nil, err
	}
	return networkPolicyOf(u), nil
}

func (h *Handler) networkPoliciesUpdate(ctx apigen.Context, req *apigen.NetworkPolicyUpdateRequest) (*pq.NetworkPolicyEvent, error) {
	u, err := h.PostV1NetworkPoliciesUpdate(ctx, req)
	if err != nil {
		return nil, err
	}
	return networkPolicyOf(u), nil
}

func (h *Handler) secretsCreate(ctx apigen.Context, req *apigen.SecretCreateRequest) (*pq.SecretEvent, error) {
	u, err := h.PostV1SecretsCreate(ctx, req)
	if err != nil {
		return nil, err
	}
	return secretOf(u), nil
}

func (h *Handler) secretsSet(ctx apigen.Context, req *apigen.SecretSetRequest) (*pq.SecretEvent, error) {
	u, err := h.PostV1SecretsSet(ctx, req)
	if err != nil {
		return nil, err
	}
	return secretOf(u), nil
}

func (h *Handler) secretsGenerate(ctx apigen.Context, req *apigen.SecretGenerateRequest) (*pq.SecretEvent, error) {
	u, err := h.PostV1SecretsGenerate(ctx, req)
	if err != nil {
		return nil, err
	}
	return secretOf(u), nil
}

func (h *Handler) secretsMove(ctx apigen.Context, req *apigen.SecretMoveRequest) (*pq.SecretEvent, error) {
	u, err := h.PostV1SecretsMove(ctx, req)
	if err != nil {
		return nil, err
	}
	return secretOf(u), nil
}

func (h *Handler) plainValuesCreate(ctx apigen.Context, req *apigen.PlainValueCreateRequest) (*pq.PlainValueEvent, error) {
	u, err := h.PostV1PlainValuesCreate(ctx, req)
	if err != nil {
		return nil, err
	}
	return configOf(u), nil
}

func (h *Handler) plainValuesRename(ctx apigen.Context, req *apigen.PlainValueRenameRequest) (*pq.PlainValueEvent, error) {
	u, err := h.PostV1PlainValuesRename(ctx, req)
	if err != nil {
		return nil, err
	}
	return configOf(u), nil
}

func (h *Handler) plainValuesMove(ctx apigen.Context, req *apigen.PlainValueMoveRequest) (*pq.PlainValueEvent, error) {
	u, err := h.PostV1PlainValuesMove(ctx, req)
	if err != nil {
		return nil, err
	}
	return configOf(u), nil
}

func (h *Handler) assetsMove(ctx apigen.Context, req *apigen.AssetMoveRequest) (*pq.AssetEvent, error) {
	u, err := h.PostV1AssetsMove(ctx, req)
	if err != nil {
		return nil, err
	}
	return assetOf(u), nil
}

func (h *Handler) accessGrantTemplatesCreate(ctx apigen.Context, req *apigen.AuthzGrantTemplateCreateRequest) (*apigen.AuthzGrantTemplate, error) {
	u, err := h.PostV1AccessGrantTemplatesCreate(ctx, req)
	if err != nil {
		return nil, err
	}
	return grantTemplateOf(u), nil
}

func (h *Handler) accessGrantTemplatesUpdate(ctx apigen.Context, req *apigen.AuthzGrantTemplateUpdateRequest) (*apigen.AuthzGrantTemplate, error) {
	u, err := h.PostV1AccessGrantTemplatesUpdate(ctx, req)
	if err != nil {
		return nil, err
	}
	return grantTemplateOf(u), nil
}

func (h *Handler) accessGrantsCreate(ctx apigen.Context, req *apigen.AuthzGrantCreateRequest) (*apigen.AuthzGrant, error) {
	u, err := h.PostV1AccessGrantsCreate(ctx, req)
	if err != nil {
		return nil, err
	}
	return grantOf(u), nil
}
