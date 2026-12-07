package webuihandler

import (
	"context"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/netpolicy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const (
	deploymentMoves = apigen.OperationGroup_OPERATION_GROUP_DEPLOYMENT_MOVE
	plainValueMoves = apigen.OperationGroup_OPERATION_GROUP_PLAIN_VALUE_MOVE
	assetMoves      = apigen.OperationGroup_OPERATION_GROUP_ASSET_MOVE
	secretMoves     = apigen.OperationGroup_OPERATION_GROUP_SECRET_MOVE
)

// deploymentCreateRequest is the create of a deployment as a test states it.
type deploymentCreateRequest struct {
	Name       string
	SpaceID    uint64
	Spec       apigen.DeploymentSpec
	Scheduling apigen.Scheduling
}

// deploymentUpdateRequest is one kind of change to a deployment. Version is
// the version the write states, and zero states the one after the version
// the deployment is at.
type deploymentUpdateRequest struct {
	DeploymentID uint64
	Version      uint32
	Update       deploymentUpdateOneof
}

type deploymentUpdateOneof struct {
	VersionOnly *versionOnlyUpdate
	RunningOnly *runningOnlyUpdate
	Spec        *specUpdate
	Restart     *restartUpdate
}

type versionOnlyUpdate struct{ TargetVersion string }

type runningOnlyUpdate struct{ DesiredRunning bool }

type specUpdate struct{ Spec apigen.DeploymentSpec }

type restartUpdate struct{}

// deploymentMoveRequest is the move of a deployment to another space. The
// lists name the referrers whose update the write states. Version is the
// version the delete of the source states, and zero states the one after the
// version the source is at.
type deploymentMoveRequest struct {
	DeploymentID               uint64
	Version                    uint32
	SpaceID                    uint64
	ReferencingDeployments     []apigen.DeploymentExpectedBlockSeq
	ReferencingNetworkPolicies []apigen.NetworkPolicyExpectedBlockSeq
}

// plainValueMoveRequest is the move of a plain value to a directory of its
// space, or with a space_id to another space.
type plainValueMoveRequest struct {
	PlainValueID           uint64
	VaultDirectoryID       apigen.Maybe[uint64]
	SpaceID                apigen.Maybe[uint64]
	ReferencingDeployments []apigen.DeploymentExpectedBlockSeq
}

// secretMoveRequest is the move of a secret to a directory of its space, or
// with a space_id to another space.
type secretMoveRequest struct {
	SecretID               uint64
	VaultDirectoryID       apigen.Maybe[uint64]
	SpaceID                apigen.Maybe[uint64]
	ReferencingDeployments []apigen.DeploymentExpectedBlockSeq
}

// assetMoveRequest is the move of an asset to a directory of its space, or
// with a space_id to another space.
type assetMoveRequest struct {
	AssetID                uint64
	AssetDirectoryID       apigen.Maybe[uint64]
	SpaceID                apigen.Maybe[uint64]
	ReferencingDeployments []apigen.DeploymentExpectedBlockSeq
}

func copyDeployment(d *apigen.Deployment) *apigen.Deployment {
	entity, err := apigen.DecodeCoreEntity((&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: d}}).EncodeUnchecked())
	if err != nil {
		panic(err)
	}
	out := entity.Value.Deployment
	out.DropRemovedFields()
	return out
}

// normalDeployment is the deployment in normal form, as a client states it.
// A deployment the rules refuse is returned as it is, so the write refuses it.
func (h *Handler) normalDeployment(existing *apigen.DeploymentRecord, d *apigen.Deployment) *apigen.Deployment {
	if normal, err := state.NormalDeployment(h.Store.Queries(), existing, d, nil); err == nil {
		return normal
	}
	return d
}

// deploymentWith is the deployment a client states for one kind of change to
// the deployment it holds.
func deploymentWith(existing *apigen.DeploymentRecord, change deploymentUpdateOneof) (*apigen.Deployment, error) {
	updated := &apigen.DeploymentRecord{Deployment: *copyDeployment(&existing.Deployment)}
	switch {
	case change.VersionOnly != nil:
		if err := updated.SetWorkloadState(change.VersionOnly.TargetVersion, true); err != nil {
			return nil, deployrules.InvalidConfigErrf("spec: %v", err)
		}
	case change.RunningOnly != nil:
		if err := updated.SetWorkloadState(updated.WorkloadVersion(), change.RunningOnly.DesiredRunning); err != nil {
			return nil, deployrules.InvalidConfigErrf("spec: %v", err)
		}
	case change.Spec != nil:
		updated.Deployment.Spec = change.Spec.Spec
	case change.Restart != nil:
		updated.Deployment.Scheduling.RestartGeneration++
	}
	return &updated.Deployment, nil
}

// deploymentCreateMutation is the create of a deployment as a client states
// it: the whole deployment in normal form.
func (h *Handler) deploymentCreateMutation(req *deploymentCreateRequest) apigen.Mutation {
	d := h.normalDeployment(nil, &apigen.Deployment{Scheduling: req.Scheduling, SpaceID: req.SpaceID, Name: req.Name, Spec: req.Spec})
	return writeMutationOf(pq.Create, deploymentEntity, 0, 1, apigen.CoreEntityValueOneof{Deployment: d})
}

// deploymentsCreate creates a deployment and answers it as the receipt holds it.
func (h *Handler) deploymentsCreate(ctx apigen.Context, req *deploymentCreateRequest) (*apigen.DeploymentRecord, error) {
	frame, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{h.deploymentCreateMutation(req)}})
	if err != nil {
		return nil, err
	}
	return deploymentOf(frame), nil
}

// deploymentUpdateMutation is the update of a deployment as a client states
// it: the deployment the store holds with the one change of the request made
// to it, in normal form. For a deleted deployment it is the update of a
// client that still holds the document the delete removed.
func (h *Handler) deploymentUpdateMutation(req *deploymentUpdateRequest) (apigen.Mutation, error) {
	existing := h.readableDeployment(req.DeploymentID)
	if existing == nil {
		existing = &apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: req.DeploymentID}}
	}
	d, err := deploymentWith(existing, req.Update)
	if err != nil {
		return apigen.Mutation{}, err
	}
	version := req.Version
	if version == 0 {
		version = existing.Version() + 1
	}
	return writeMutationOf(pq.Update, deploymentEntity, req.DeploymentID, version, apigen.CoreEntityValueOneof{Deployment: h.normalDeployment(existing, d)}), nil
}

// deploymentsUpdate updates a deployment and answers it as the receipt holds it.
func (h *Handler) deploymentsUpdate(ctx apigen.Context, req *deploymentUpdateRequest) (*apigen.DeploymentRecord, error) {
	m, err := h.deploymentUpdateMutation(req)
	if err != nil {
		return nil, err
	}
	frame, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{m}})
	if err != nil {
		return nil, err
	}
	return deploymentOf(frame), nil
}

// clusterSettingsUpdate writes the cluster settings whole, with the network
// prefix the cluster has.
func (h *Handler) clusterSettingsUpdate(ctx apigen.Context, settings *apigen.ClusterSettings) (*apigen.BlockFrame, error) {
	config := &apigen.SystemConfig{ID: uint32(pq.SystemConfigEntityID), Settings: *settings, NetworkUlaPrefix: h.SystemConfig.Snapshot().NetworkUlaPrefix}
	return writeEntity(h, ctx, pq.Update, systemConfigEntity, pq.SystemConfigEntityID, apigen.CoreEntityValueOneof{SystemConfig: config})
}

// cloneMutationOf is the first mutation of a move: the clone of source, which
// states no id.
func cloneMutationOf(typ apigen.CoreEntityType, source uint64, v apigen.CoreEntityValueOneof) apigen.Mutation {
	m := writeMutationOf(pq.Clone, typ, 0, 1, v)
	m.Header.SourceID = source
	return m
}

// referrerUpdate is the update a move states for a deployment that
// references its source: every reference to the source names to.
func (h *Handler) referrerUpdate(id uint64, t state.ReferenceType, source uint64, to state.ReferenceTarget) apigen.Mutation {
	d := &apigen.Deployment{ID: id}
	if existing := h.readableDeployment(id); existing != nil {
		d = copyDeployment(&existing.Deployment)
		state.RewriteReferences(&d.Spec, t, source, to)
	}
	return nextMutation(h, pq.Update, deploymentEntity, id, apigen.CoreEntityValueOneof{Deployment: d})
}

// deploymentMoveMutations is the move of a deployment as a client states it:
// the clone in the destination space on the volume of the source, the update
// of each listed referrer with the clone named by its placeholder, and the
// delete of the source.
func (h *Handler) deploymentMoveMutations(req *deploymentMoveRequest) []apigen.Mutation {
	placeholder := apigen.PlaceholderID(0)
	clone := &apigen.Deployment{SpaceID: req.SpaceID}
	if source := h.readableDeployment(req.DeploymentID); source != nil {
		clone = copyDeployment(&source.Deployment)
		clone.ID, clone.SpaceID, clone.VolumeID = 0, req.SpaceID, apigen.Some(source.Deployment.ResolvedVolumeID())
	}
	ms := []apigen.Mutation{cloneMutationOf(deploymentEntity, req.DeploymentID, apigen.CoreEntityValueOneof{Deployment: clone})}
	for _, item := range req.ReferencingDeployments {
		ms = append(ms, h.referrerUpdate(item.DeploymentID, state.DeploymentReference, req.DeploymentID, state.ReferenceTarget{ID: placeholder, SpaceID: req.SpaceID}))
	}
	for _, item := range req.ReferencingNetworkPolicies {
		next := apigen.NetworkPolicy{}
		if existing, err := h.Queries.GetNetworkPolicy(context.Background(), item.NetworkPolicyID); err == nil {
			next = netpolicy.RewriteDeployment(existing.Value, req.DeploymentID, placeholder)
		}
		next.ID = item.NetworkPolicyID
		ms = append(ms, nextMutation(h, pq.Update, networkPolicyEntity, item.NetworkPolicyID, apigen.CoreEntityValueOneof{NetworkPolicy: &next}))
	}
	version := req.Version
	if version == 0 {
		version = seedVersion(h.Store, deploymentEntity, req.DeploymentID)
	}
	return append(ms, writeMutationOf(pq.Delete, deploymentEntity, req.DeploymentID, version, apigen.CoreEntityValueOneof{}))
}

// movedLeaf is the clone in the receipt of a move: the entity of the type
// with the newest id.
func movedLeaf(frame *apigen.BlockFrame, typ apigen.CoreEntityType) *heldLeaf {
	if frame == nil {
		return nil
	}
	var out *heldLeaf
	for _, leaf := range leavesOfFrame(frame) {
		if leaf.place.EntityType != typ {
			continue
		}
		if out == nil || leaf.place.EntityID > out.place.EntityID || leaf.place.EntityID == out.place.EntityID && leaf.place.Version >= out.place.Version {
			out = &leaf
		}
	}
	return out
}

// deploymentsMove moves a deployment to another space and answers the clone
// as the receipt holds it.
func (h *Handler) deploymentsMove(ctx apigen.Context, req *deploymentMoveRequest) (*apigen.DeploymentRecord, error) {
	frame, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: deploymentMoves, Mutations: h.deploymentMoveMutations(req)})
	if err != nil {
		return nil, err
	}
	return deploymentOfLeaf(movedLeaf(frame, deploymentEntity)), nil
}

// valueMoveMutations is the move of a plain value or an asset as a client
// states it: clone, the update of each listed referrer with the clone named
// by its placeholder at version 1, and the delete of the source.
func (h *Handler) valueMoveMutations(typ apigen.CoreEntityType, t state.ReferenceType, source uint64, clone apigen.CoreEntityValueOneof, referrers []apigen.DeploymentExpectedBlockSeq) []apigen.Mutation {
	ms := []apigen.Mutation{cloneMutationOf(typ, source, clone)}
	for _, item := range referrers {
		ms = append(ms, h.referrerUpdate(item.DeploymentID, t, source, state.ReferenceTarget{ID: apigen.PlaceholderID(0), Version: 1}))
	}
	return append(ms, nextMutation(h, pq.Delete, typ, source, apigen.CoreEntityValueOneof{}))
}

// heldPlainValue is the plain value the store holds, and an empty one for
// an id it does not hold.
func heldPlainValue(h *Handler, id uint64) (apigen.PlainValue, bool) {
	existing, ok := values.GetPlainValue(h.Store.Queries(), id)
	if !ok {
		return apigen.PlainValue{ID: id}, false
	}
	held := existing.Value
	held.ID = id
	return held, true
}

// heldAsset is the asset the store holds, and an empty one for an id it does
// not hold.
func heldAsset(h *Handler, id uint64) (apigen.Asset, bool) {
	existing, ok := assets.GetAsset(h.Store.Queries(), id)
	if !ok {
		return apigen.Asset{ID: id}, false
	}
	held := existing.Value
	held.ID = id
	return held, true
}

// plainValueMoveMutations is the move of a plain value to another space as a
// client states it.
func (h *Handler) plainValueMoveMutations(req *plainValueMoveRequest) []apigen.Mutation {
	clone, _ := heldPlainValue(h, req.PlainValueID)
	clone.ID, clone.SpaceID, clone.Fs.DirectoryID = 0, nodes.NormalizedUserSpaceID(req.SpaceID.Value), values.DirectoryRef(values.DirectoryID(req.VaultDirectoryID))
	return h.valueMoveMutations(plainValueEntity, state.PlainValueReference, req.PlainValueID, apigen.CoreEntityValueOneof{PlainValue: &clone}, req.ReferencingDeployments)
}

// plainValuesMove moves a plain value: within its space by an update of its
// directory, and to another space by the write of a move. It answers the
// plain value as the receipt holds it.
func (h *Handler) plainValuesMove(ctx apigen.Context, req *plainValueMoveRequest) (*pq.PlainValueEvent, error) {
	held, ok := heldPlainValue(h, req.PlainValueID)
	var frame *apigen.BlockFrame
	var err error
	if !req.SpaceID.Present || ok && nodes.NormalizedUserSpaceID(req.SpaceID.Value) == held.SpaceID {
		held.Fs.DirectoryID = values.DirectoryRef(values.DirectoryID(req.VaultDirectoryID))
		frame, err = updateEntity(h, ctx, &held)
	} else {
		frame, err = h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: plainValueMoves, Mutations: h.plainValueMoveMutations(req)})
	}
	if err != nil {
		return nil, err
	}
	return configOf(frame), nil
}

// secretMoveMutations is the move of a secret to another space as a client
// states it: the clone holds the key of the secret and its place, and no
// value.
func (h *Handler) secretMoveMutations(req *secretMoveRequest) []apigen.Mutation {
	var clone apigen.Secret
	if held, ok := secrets.Get(h.Store.Queries(), req.SecretID); ok {
		clone.Fs.Key = held.Value.Fs.Key
	}
	clone.SpaceID, clone.Fs.DirectoryID = nodes.NormalizedUserSpaceID(req.SpaceID.Value), values.DirectoryRef(values.DirectoryID(req.VaultDirectoryID))
	return h.valueMoveMutations(secretEntity, state.SecretReference, req.SecretID, apigen.CoreEntityValueOneof{Secret: &clone}, req.ReferencingDeployments)
}

// assetMoveMutations is the move of an asset to another space as a client
// states it.
func (h *Handler) assetMoveMutations(req *assetMoveRequest) []apigen.Mutation {
	clone, _ := heldAsset(h, req.AssetID)
	clone.ID, clone.SpaceID, clone.Fs.DirectoryID = 0, nodes.NormalizedUserSpaceID(req.SpaceID.Value), values.DirectoryRef(values.DirectoryID(req.AssetDirectoryID))
	return h.valueMoveMutations(assetEntity, state.AssetReference, req.AssetID, apigen.CoreEntityValueOneof{Asset: &clone}, req.ReferencingDeployments)
}

// assetsMove moves an asset: within its space by an update of its directory,
// and to another space by the write of a move. It answers the asset as the
// receipt holds it.
func (h *Handler) assetsMove(ctx apigen.Context, req *assetMoveRequest) (*pq.AssetEvent, error) {
	held, ok := heldAsset(h, req.AssetID)
	var frame *apigen.BlockFrame
	var err error
	if !req.SpaceID.Present || ok && nodes.NormalizedUserSpaceID(req.SpaceID.Value) == held.SpaceID {
		held.Fs.DirectoryID = values.DirectoryRef(values.DirectoryID(req.AssetDirectoryID))
		frame, err = writeEntity(h, ctx, pq.Update, assetEntity, req.AssetID, apigen.CoreEntityValueOneof{Asset: &held})
	} else {
		frame, err = h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: assetMoves, Mutations: h.assetMoveMutations(req)})
	}
	if err != nil {
		return nil, err
	}
	return assetOf(frame), nil
}
