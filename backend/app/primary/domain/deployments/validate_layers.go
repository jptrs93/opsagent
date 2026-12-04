package deployments

import (
	"context"
	"fmt"
	"net/http"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var NodeSpaceNotAllowedErr = apigen.NewApiErr(
	"This node may not run deployments of that space",
	"node_space_not_allowed", http.StatusConflict)

var NodeDrainingErr = apigen.NewApiErr(
	"This node is draining and does not accept running deployments",
	"node_draining", http.StatusConflict)

func validateDeployment(def *apigen.Deployment) error {
	if def.Name == "" {
		return InvalidConfigErrf("name is required")
	}
	if err := validateScheduling(&def.Scheduling); err != nil {
		return err
	}
	if def.SpaceID > uint64(network.MaxSpaceID) {
		return InvalidConfigErrf("spaceId must be between 0 and %d", network.MaxSpaceID)
	}
	return validateNixWorkloadVersion(def)
}

// SystemSpaceErr refuses a user deployment in space 0, which the primary
// reserves for its own deployments.
func SystemSpaceErr() error {
	return InvalidConfigErrf("spaceId must be between 1 and %d", network.MaxSpaceID)
}

// validateScheduling accepts exactly one dedicated node until multi-node
// placement lands: the node is part of a deployment's identity, so an empty
// list is not yet a legal draft.
func validateScheduling(scheduling *apigen.Scheduling) error {
	if scheduling.Placement.Value.DedicatedNodes == nil {
		return InvalidConfigErrf("scheduling.dedicatedNodes is required")
	}
	nodes := scheduling.Placement.Value.DedicatedNodes.Nodes
	if len(nodes) != 1 {
		return InvalidConfigErrf("scheduling.dedicatedNodes.nodes must name exactly one node")
	}
	if nodes[0] == 0 {
		return InvalidConfigErrf("scheduling.dedicatedNodes.nodes: node id must be positive")
	}
	return nil
}

// validateInternalSpecUnchanged lets a system deployment's spec change only in
// its workload version.
func validateInternalSpecUnchanged(existing, updated *apigen.DeploymentRecord) error {
	if !internaldeploy.IsInternalConfig(existing) {
		return nil
	}
	base, err := cloneDeploymentSpec(&existing.Deployment.Spec)
	if err != nil {
		return err
	}
	if err := base.SetWorkloadVersion(updated.Deployment.Spec.WorkloadVersion()); err != nil {
		return InvalidConfigErrf("spec: %v", err)
	}
	if !pq.DeploymentSpecsEqual(base, &updated.Deployment.Spec) {
		return InvalidConfigErrf("opendeploy system deployment identity and spec are internal-only")
	}
	return nil
}

// Call under the write lock: a node access policy write checks placements
// under the same lock, so neither can slip past the other.
func validateNodeAllowsSpace(ctx context.Context, q *pq.Queries, live nodes.LiveState, nodeID, spaceID uint64) error {
	node := live.Nodes[nodeID]
	if node == nil {
		return InvalidConfigErrf("node is not registered")
	}
	policies, err := q.NodeAccessPolicyValues(ctx)
	if err != nil {
		return err
	}
	decision := nodeaccess.Decide(policies, nodeID, nodeaccess.Run, spaceID)
	if decision.Allowed {
		return nil
	}
	space, err := q.GetSpace(ctx, spaceID)
	if err != nil {
		return err
	}
	e := NodeSpaceNotAllowedErr
	e.DisplayErr = nodeaccess.Refusal(node.Name, space.Name, decision)
	return e
}

func validateNodeNotDraining(live nodes.LiveState, updated, existing *apigen.DeploymentRecord) error {
	node := live.Nodes[updated.Deployment.PlacementNodeID()]
	if node == nil || node.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING {
		return nil
	}
	if existing != nil && existing.Deployment.PlacementNodeID() == updated.Deployment.PlacementNodeID() && !updated.WorkloadRunning() {
		return nil
	}
	return NodeDrainingErr
}

func validateNoDuplicateIdentity(live nodes.LiveState, updated *apigen.DeploymentRecord) error {
	for _, other := range live.Deployments {
		if other.Deployment.ID == updated.Deployment.ID {
			continue
		}
		if storage.DeploymentKeyMatches(other.Deployment, updated.Deployment.PlacementNodeID(), updated.Deployment.SpaceID, updated.Deployment.Name) {
			return DuplicateErr
		}
	}
	return nil
}

// validateVolumeHolder is the backstop of the rule that no two live
// deployments resolve to one volume. live must not hold a deployment the same
// commit deletes.
func validateVolumeHolder(live nodes.LiveState, deploymentID, volumeID uint64) error {
	for _, other := range live.Deployments {
		if other.Deployment.ID == deploymentID || other.Deleted || other.Deployment.ResolvedVolumeID() != volumeID {
			continue
		}
		e := VolumeHeldErr
		e.DisplayErr = fmt.Sprintf("Volume %d is held by deployment %d", volumeID, other.Deployment.ID)
		return e
	}
	return nil
}

func deploymentCreateChecks(ctx context.Context, q *pq.Queries, live nodes.LiveState, reservations []ingressplan.Reservation, updated *apigen.DeploymentRecord) []func() error {
	dep := &updated.Deployment
	return []func() error{
		func() error {
			if internaldeploy.IsInternalIdentity(dep.SpaceID, dep.Name) {
				return InvalidConfigErrf("opendeploy system deployment identity is internal-only")
			}
			return nil
		},
		func() error { return validateNoDuplicateIdentity(live, updated) },
		func() error { return validateNodeAllowsSpace(ctx, q, live, dep.PlacementNodeID(), dep.SpaceID) },
		func() error { return validateNodeNotDraining(live, updated, nil) },
		func() error {
			return ValidateNodeNetworkingClaims(live, reservations, dep.PlacementNodeID(), dep.ID, &dep.Spec)
		},
		func() error {
			return validateAddressEnvRefs(live, dep.PlacementNodeID(), dep.ID, dep.SpaceID, &dep.Spec)
		},
		func() error {
			return validateCrossDeploymentMountSources(live, &dep.Spec, dep.PlacementNodeID(), dep.ID, dep.SpaceID)
		},
		func() error { return validateIssuedTLSNames(&dep.Spec, dep.ID, dep.SpaceID) },
		func() error { return validateIngressDomains(ctx, q, dep) },
		func() error { return validateAcmeMethods(live, dep) },
		func() error { return validateRefSpaces(ctx, q, &dep.Spec, dep.SpaceID, nil) },
	}
}

func validateDeploymentUpdate(ctx context.Context, q *pq.Queries, live nodes.LiveState, reservations []ingressplan.Reservation, updated *apigen.DeploymentRecord, expectedBlockSeq int64, staged *values.StagedClone) error {
	existing := live.Deployments[updated.Deployment.ID]
	if existing == nil || existing.Deleted {
		return NotFoundErr
	}
	if expectedBlockSeq != 0 && existing.BlockSeq() > expectedBlockSeq {
		return InvalidConfigErrf("deployment %d changed since it was loaded", existing.Deployment.ID)
	}
	if err := CheckChange(existing, updated); err != nil {
		return err
	}
	dep := &updated.Deployment
	if err := validateIngressDomains(ctx, q, dep); err != nil {
		return err
	}
	return updateRules(ctx, q, live, reservations, existing, updated, stagedClone(staged))
}

// updateRules is the rules of an update that read other entities, but for
// the hostnames the space may publish.
func updateRules(ctx context.Context, q *pq.Queries, live nodes.LiveState, reservations []ingressplan.Reservation, existing, updated *apigen.DeploymentRecord, staged Staged) error {
	dep := &updated.Deployment
	if err := validateNodeNotDraining(live, updated, existing); err != nil {
		return err
	}
	if dep.Spec.Networking.Mode != apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL &&
		UsesAddressID(live, IDSet([]uint64{dep.ID})) {
		return InvalidConfigErrf("deployment networking cannot leave virtual mode while address references exist")
	}
	return specRules(ctx, q, live, reservations, dep, staged)
}

// specRules is the rules of a spec that read other entities: the claims of
// the node, the deployments it names, and the values it pins.
func specRules(ctx context.Context, q *pq.Queries, live nodes.LiveState, reservations []ingressplan.Reservation, dep *apigen.Deployment, staged Staged) error {
	node := dep.PlacementNodeID()
	if err := ValidateNodeNetworkingClaims(live, reservations, node, dep.ID, &dep.Spec); err != nil {
		return err
	}
	if err := validateAddressEnvRefs(live, node, dep.ID, dep.SpaceID, &dep.Spec); err != nil {
		return err
	}
	if err := validateCrossDeploymentMountSources(live, &dep.Spec, node, dep.ID, dep.SpaceID); err != nil {
		return err
	}
	if err := validateIssuedTLSNames(&dep.Spec, dep.ID, dep.SpaceID); err != nil {
		return err
	}
	if err := validateAcmeMethods(live, dep); err != nil {
		return err
	}
	return validateRefSpaces(ctx, q, &dep.Spec, dep.SpaceID, staged)
}
