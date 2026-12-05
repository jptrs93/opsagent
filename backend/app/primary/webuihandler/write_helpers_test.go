package webuihandler

import (
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// writeEntityAt writes one mutation that states version through PostV1Write.
const entityWrites = apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES

const (
	spaceEntity             = apigen.CoreEntityType_CORE_ENTITY_SPACE
	assetDirectoryEntity    = apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY
	nodeAccessPolicyEntity  = apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY
	spaceDomainPolicyEntity = apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY
	vaultDirectoryEntity    = apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY
)

func writeEntityAt(h *Handler, ctx apigen.Context, kind apigen.MutationKind, typ apigen.CoreEntityType, id uint64, version uint32, v apigen.CoreEntityValueOneof) (*apigen.BlockFrame, error) {
	return h.PostV1Write(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{writeMutationOf(kind, typ, id, version, v)}})
}

const networkPolicyEntity = apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY

// nextMutation is a mutation that states the version after the one the entity is at.
func nextMutation(h *Handler, kind apigen.MutationKind, typ apigen.CoreEntityType, id uint64, v apigen.CoreEntityValueOneof) apigen.Mutation {
	version := uint32(1)
	if kind != pq.Create {
		version = seedVersion(h.Store, typ, id)
	}
	return writeMutationOf(kind, typ, id, version, v)
}

// writeEntity writes one mutation through PostV1Write at the version after the one the entity is at.
func writeEntity(h *Handler, ctx apigen.Context, kind apigen.MutationKind, typ apigen.CoreEntityType, id uint64, v apigen.CoreEntityValueOneof) (*apigen.BlockFrame, error) {
	return h.PostV1Write(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{nextMutation(h, kind, typ, id, v)}})
}

// entityBody is an entity as the body of a mutation, with its type and id.
func entityBody(e any) (apigen.CoreEntityType, uint64, apigen.CoreEntityValueOneof) {
	switch e := e.(type) {
	case *apigen.Space:
		return spaceEntity, e.ID, apigen.CoreEntityValueOneof{Space: e}
	case *apigen.VaultDirectory:
		return vaultDirectoryEntity, e.ID, apigen.CoreEntityValueOneof{VaultDirectory: e}
	case *apigen.AssetDirectory:
		return assetDirectoryEntity, e.ID, apigen.CoreEntityValueOneof{AssetDirectory: e}
	case *apigen.NetworkPolicy:
		return networkPolicyEntity, e.ID, apigen.CoreEntityValueOneof{NetworkPolicy: e}
	case *apigen.SpaceDomainPolicy:
		return spaceDomainPolicyEntity, e.ID, apigen.CoreEntityValueOneof{SpaceDomainPolicy: e}
	case *apigen.NodeAccessPolicy:
		return nodeAccessPolicyEntity, e.ID, apigen.CoreEntityValueOneof{NodeAccessPolicy: e}
	case *apigen.AuthzGrant:
		return grantEntity, e.ID, apigen.CoreEntityValueOneof{AuthzGrant: e}
	case *apigen.AuthzGrantTemplate:
		return grantTemplateEntity, e.ID, apigen.CoreEntityValueOneof{AuthzGrantTemplate: e}
	case *apigen.PlainValue:
		return plainValueEntity, e.ID, apigen.CoreEntityValueOneof{PlainValue: e}
	case *apigen.Node:
		return nodeEntity, e.ID, apigen.CoreEntityValueOneof{Node: e}
	}
	panic(fmt.Sprintf("entityBody: %T is not an entity a test writes", e))
}

// createEntity writes the create of an entity through PostV1Write.
func createEntity(h *Handler, ctx apigen.Context, e any) (*apigen.BlockFrame, error) {
	typ, _, v := entityBody(e)
	return writeEntity(h, ctx, pq.Create, typ, 0, v)
}

// updateEntity writes the update of an entity through PostV1Write.
func updateEntity(h *Handler, ctx apigen.Context, e any) (*apigen.BlockFrame, error) {
	typ, id, v := entityBody(e)
	return writeEntity(h, ctx, pq.Update, typ, id, v)
}

// updateEntityAt writes the update of an entity as a caller that read it at the version before version.
func updateEntityAt(h *Handler, ctx apigen.Context, version uint32, e any) (*apigen.BlockFrame, error) {
	typ, id, v := entityBody(e)
	return writeEntityAt(h, ctx, pq.Update, typ, id, version, v)
}

// deleteEntity writes the delete of an entity through PostV1Write.
func deleteEntity(h *Handler, ctx apigen.Context, typ apigen.CoreEntityType, id uint64) error {
	_, err := writeEntity(h, ctx, pq.Delete, typ, id, apigen.CoreEntityValueOneof{})
	return err
}

// spacesCreate creates a space and answers it as the receipt holds it.
func (h *Handler) spacesCreate(ctx apigen.Context, name string) (*apigen.Space, error) {
	frame, err := createEntity(h, ctx, &apigen.Space{Name: name})
	if err != nil {
		return nil, err
	}
	return writtenEntity(frame, spaceEntity).entity.Value.Space, nil
}

// vaultDirectoriesWrite writes a vault directory and answers it as the receipt holds it.
func (h *Handler) vaultDirectoriesWrite(ctx apigen.Context, kind apigen.MutationKind, d *apigen.VaultDirectory) (*apigen.VaultDirectory, error) {
	frame, err := writeEntity(h, ctx, kind, vaultDirectoryEntity, d.ID, apigen.CoreEntityValueOneof{VaultDirectory: d})
	if err != nil {
		return nil, err
	}
	return writtenEntity(frame, vaultDirectoryEntity).entity.Value.VaultDirectory, nil
}

// assetDirectoriesWrite writes an asset directory and answers it as the receipt holds it.
func (h *Handler) assetDirectoriesWrite(ctx apigen.Context, kind apigen.MutationKind, d *apigen.AssetDirectory) (*apigen.AssetDirectory, error) {
	frame, err := writeEntity(h, ctx, kind, assetDirectoryEntity, d.ID, apigen.CoreEntityValueOneof{AssetDirectory: d})
	if err != nil {
		return nil, err
	}
	return writtenEntity(frame, assetDirectoryEntity).entity.Value.AssetDirectory, nil
}

// networkPoliciesCreate creates a network policy and answers it as the receipt holds it.
func (h *Handler) networkPoliciesCreate(ctx apigen.Context, policy *apigen.NetworkPolicy) (*pq.NetworkPolicyEvent, error) {
	frame, err := createEntity(h, ctx, policy)
	if err != nil {
		return nil, err
	}
	return networkPolicyOf(frame), nil
}

// accessGrantTemplatesCreate creates a grant template and answers it as the receipt holds it.
func (h *Handler) accessGrantTemplatesCreate(ctx apigen.Context, template *apigen.AuthzGrantTemplate) (*apigen.AuthzGrantTemplate, error) {
	frame, err := createEntity(h, ctx, template)
	if err != nil {
		return nil, err
	}
	return grantTemplateOf(frame), nil
}

// accessGrantTemplatesUpdate updates a grant template and answers it as the receipt holds it.
func (h *Handler) accessGrantTemplatesUpdate(ctx apigen.Context, template *apigen.AuthzGrantTemplate) (*apigen.AuthzGrantTemplate, error) {
	frame, err := updateEntity(h, ctx, template)
	if err != nil {
		return nil, err
	}
	return grantTemplateOf(frame), nil
}

// accessGrantsCreate creates a grant and answers it as the receipt holds it.
func (h *Handler) accessGrantsCreate(ctx apigen.Context, grant *apigen.AuthzGrant) (*apigen.AuthzGrant, error) {
	frame, err := createEntity(h, ctx, grant)
	if err != nil {
		return nil, err
	}
	return grantOf(frame), nil
}

// nodesChange writes the node with change made to it.
func (h *Handler) nodesChange(ctx apigen.Context, id uint64, change func(*apigen.Node)) (*pq.NodeEvent, error) {
	row, err := h.Queries.GetNodeRowByID(ctx, id)
	if err != nil {
		return nil, err
	}
	node := row.Event.Value
	change(&node)
	frame, err := updateEntity(h, ctx, &node)
	if err != nil {
		return nil, err
	}
	return nodeOf(frame), nil
}

// nodesRename gives a node a name.
func (h *Handler) nodesRename(ctx apigen.Context, id uint64, name string) (*pq.NodeEvent, error) {
	return h.nodesChange(ctx, id, func(node *apigen.Node) { node.Operator.Name = name })
}

// nodesDrain moves a member node between draining and normal.
func (h *Handler) nodesDrain(ctx apigen.Context, id uint64, draining bool) (*pq.NodeEvent, error) {
	return h.nodesChange(ctx, id, func(node *apigen.Node) {
		node.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL
		if draining {
			node.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING
		}
	})
}

// plainValuesCreate creates a plain value and answers it as the receipt holds it.
func (h *Handler) plainValuesCreate(ctx apigen.Context, spaceID, directoryID uint64, key, value string) (*pq.PlainValueEvent, error) {
	frame, err := createEntity(h, ctx, &apigen.PlainValue{
		Fs: apigen.PlainValueFs{Key: key, DirectoryID: values.DirectoryRef(directoryID)}, SpaceID: spaceID, Value: value,
	})
	if err != nil {
		return nil, err
	}
	return configOf(frame), nil
}

// plainValueWith is the plain value the store holds with change made to it.
func plainValueWith(h *Handler, id uint64, change func(*apigen.PlainValue)) *apigen.PlainValue {
	existing, _ := values.GetPlainValue(h.Store.Queries(), id)
	next := existing.Value
	next.ID = id
	change(&next)
	return &next
}

// plainValuesChange writes the plain value with change made to it.
func (h *Handler) plainValuesChange(ctx apigen.Context, id uint64, change func(*apigen.PlainValue)) (*apigen.BlockFrame, error) {
	return updateEntity(h, ctx, plainValueWith(h, id, change))
}
