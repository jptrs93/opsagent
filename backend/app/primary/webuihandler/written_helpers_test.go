package webuihandler

import (
	"fmt"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// writtenEntity is the newest leaf of a type in a receipt. A receipt states
// the write metadata of every entity it holds.
func writtenEntity(u *apigen.BlockFrame, t apigen.CoreEntityType) *heldLeaf {
	leaf := writtenLeaf(u, t)
	if leaf != nil && leaf.meta.CreatedTime == 0 {
		panic(fmt.Sprintf("receipt for %v %d carries no metadata: %+v", t, leaf.place.EntityID, leaf))
	}
	return leaf
}

func deploymentOf(u *apigen.BlockFrame) *apigen.DeploymentRecord {
	return deploymentOfLeaf(writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT))
}

func deploymentOfLeaf(m *heldLeaf) *apigen.DeploymentRecord {
	if m == nil || m.entity.Value.Deployment == nil {
		return nil
	}
	d := *m.entity.Value.Deployment
	d.ID = m.place.EntityID
	return &apigen.DeploymentRecord{Deployment: d, Metadata: m.meta}
}

func secretOf(u *apigen.BlockFrame) *pq.SecretEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_SECRET)
	if m == nil || m.entity.Value.Secret == nil {
		return nil
	}
	return &pq.SecretEvent{SecretID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.Secret}
}

func configOf(u *apigen.BlockFrame) *pq.PlainValueEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
	if m == nil || m.entity.Value.PlainValue == nil {
		return nil
	}
	return &pq.PlainValueEvent{PlainValueID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.PlainValue}
}

func assetOf(u *apigen.BlockFrame) *pq.AssetEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_ASSET)
	if m == nil || m.entity.Value.Asset == nil {
		return nil
	}
	return &pq.AssetEvent{AssetID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.Asset}
}

func nodeOf(u *apigen.BlockFrame) *pq.NodeEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_NODE)
	if m == nil || m.entity.Value.Node == nil {
		return nil
	}
	return &pq.NodeEvent{NodeID: m.place.EntityID, Meta: m.meta, Value: *m.entity.Value.Node}
}

func networkPolicyOf(u *apigen.BlockFrame) *pq.NetworkPolicyEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
	if m == nil || m.entity.Value.NetworkPolicy == nil {
		return nil
	}
	return &pq.NetworkPolicyEvent{NetworkPolicyID: m.place.EntityID, Meta: m.meta, Value: *m.entity.Value.NetworkPolicy}
}

func grantTemplateOf(u *apigen.BlockFrame) *apigen.AuthzGrantTemplate {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
	if m == nil {
		return nil
	}
	return m.entity.Value.AuthzGrantTemplate
}

func grantOf(u *apigen.BlockFrame) *apigen.AuthzGrant {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
	if m == nil {
		return nil
	}
	return m.entity.Value.AuthzGrant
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

func (h *Handler) nodesEvict(ctx apigen.Context, req *apigen.NodeEvictRequest) (*pq.NodeEvent, error) {
	u, err := h.PostV1NodesEvict(ctx, req)
	if err != nil {
		return nil, err
	}
	return nodeOf(u), nil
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
