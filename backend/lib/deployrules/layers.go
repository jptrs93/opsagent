package deployrules

import (
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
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
		return apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE,
			InvalidConfigErrf("spaceId must be between 0 and %d", network.MaxSpaceID), atSpace)
	}
	return validateNixWorkloadVersion(def)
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
		return apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE,
			InvalidConfigErrf("scheduling.dedicatedNodes.nodes: node id must be positive"), atNodes.I(0))
	}
	return nil
}

var kindOfReferred = map[apigen.CoreEntityType]apigen.AuthzEntityKind{
	apigen.CoreEntityType_CORE_ENTITY_SPACE:       apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE,
	apigen.CoreEntityType_CORE_ENTITY_NODE:        apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE,
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:  apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT,
	apigen.CoreEntityType_CORE_ENTITY_SECRET:      apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET,
	apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE,
	apigen.CoreEntityType_CORE_ENTITY_ASSET:       apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET,
}

// RefersToNothing is the refusal cause of a spec as an access refusal, when
// the deployment holds a reference to an id that no entity has: 0, or a
// number beyond what the type allows. The rules of a spec refuse such a
// reference before any lookup. A cause of another kind is returned as it is.
func RefersToNothing(d *apigen.Deployment, cause error) error {
	if cause == nil {
		return nil
	}
	for _, r := range (&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: d}}).References() {
		nothing := r.ID == 0
		switch r.Type {
		case apigen.CoreEntityType_CORE_ENTITY_SPACE:
			nothing = r.ID > uint64(network.MaxSpaceID)
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			nothing = nothing || r.ID > uint64(network.MaxDeploymentID)
		}
		if nothing {
			return apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_VIEW, kindOfReferred[r.Type], cause, r.At)
		}
	}
	return cause
}
