package webuihandler

import (
	"fmt"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// writtenEntity is the newest leaf of a type in a receipt. A receipt states
// the write metadata of every entity it holds.
func writtenEntity(u *apigen.StateFrame, t apigen.CoreEntityType) *heldLeaf {
	leaf := writtenLeaf(u, t)
	if leaf != nil && leaf.meta.CreatedTime == 0 {
		panic(fmt.Sprintf("receipt for %v %d carries no metadata: %+v", t, leaf.place.EntityID, leaf))
	}
	return leaf
}

func deploymentOf(u *apigen.StateFrame) *apigen.DeploymentRecord {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
	if m == nil || m.entity.Value.Deployment == nil {
		return nil
	}
	d := *m.entity.Value.Deployment
	d.ID = m.place.EntityID
	return &apigen.DeploymentRecord{Deployment: d, Metadata: m.meta}
}

func secretOf(u *apigen.StateFrame) *pq.SecretEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_SECRET)
	if m == nil || m.entity.Value.Secret == nil {
		return nil
	}
	return &pq.SecretEvent{SecretID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.Secret}
}

func configOf(u *apigen.StateFrame) *pq.PlainValueEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
	if m == nil || m.entity.Value.PlainValue == nil {
		return nil
	}
	return &pq.PlainValueEvent{PlainValueID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.PlainValue}
}

func assetOf(u *apigen.StateFrame) *pq.AssetEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_ASSET)
	if m == nil || m.entity.Value.Asset == nil {
		return nil
	}
	return &pq.AssetEvent{AssetID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.Asset}
}

func nodeOf(u *apigen.StateFrame) *pq.NodeEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_NODE)
	if m == nil || m.entity.Value.Node == nil {
		return nil
	}
	return &pq.NodeEvent{NodeID: m.place.EntityID, Meta: m.meta, Value: *m.entity.Value.Node}
}

func networkPolicyOf(u *apigen.StateFrame) *pq.NetworkPolicyEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
	if m == nil || m.entity.Value.NetworkPolicy == nil {
		return nil
	}
	return &pq.NetworkPolicyEvent{NetworkPolicyID: m.place.EntityID, Meta: m.meta, Value: *m.entity.Value.NetworkPolicy}
}

func grantTemplateOf(u *apigen.StateFrame) *apigen.AuthzGrantTemplate {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
	if m == nil {
		return nil
	}
	return m.entity.Value.AuthzGrantTemplate
}

func grantOf(u *apigen.StateFrame) *apigen.AuthzGrant {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
	if m == nil {
		return nil
	}
	return m.entity.Value.AuthzGrant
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
func moveReferrers(t *testing.T, h *Handler, ctx apigen.Context, entityType apigen.CoreEntityType, id, spaceID uint64) ([]apigen.DeploymentExpectedBlockSeq, []apigen.NetworkPolicyExpectedBlockSeq) {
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
