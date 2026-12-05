package deployrules

import (
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/network"
)

var NodeSpaceNotAllowedErr = apigen.NewApiErr(
	"This node may not run deployments of that space",
	"node_space_not_allowed", http.StatusConflict)

var NodeDrainingErr = apigen.NewApiErr(
	"This node is draining and does not accept running deployments",
	"node_draining", http.StatusConflict)

func ValidateDeployment(def *apigen.Deployment) error {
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
	base, err := CloneSpec(&existing.Deployment.Spec)
	if err != nil {
		return err
	}
	if err := base.SetWorkloadVersion(updated.Deployment.Spec.WorkloadVersion()); err != nil {
		return InvalidConfigErrf("spec: %v", err)
	}
	if !SpecsEqual(base, &updated.Deployment.Spec) {
		return InvalidConfigErrf("opendeploy system deployment identity and spec are internal-only")
	}
	return nil
}
