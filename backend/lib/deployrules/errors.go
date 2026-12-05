package deployrules

import (
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var NotFoundErr = apigen.NewApiErr("Deployment not found", "deployment_not_found", http.StatusNotFound)
var DuplicateErr = apigen.NewApiErr("A deployment with this name, space, and node already exists", "duplicate_deployment", http.StatusConflict)
var VolumeIDNotAllowedErr = apigen.NewApiErr("A new deployment cannot name a volume. Its volume is named by its own id", "deployment_volume_id_not_allowed", http.StatusBadRequest)
var VolumeIDFixedErr = apigen.NewApiErr("The volume of a deployment cannot be changed", "deployment_volume_id_fixed", http.StatusBadRequest)
var VolumeHeldErr = apigen.NewApiErr("The volume is held by another deployment", "deployment_volume_held", http.StatusConflict)

var SpaceFixedErr = apigen.NewApiErr("The space of a deployment cannot be changed. Use the move operation", "deployment_space_fixed", http.StatusBadRequest)
var MoveNotStoppedErr = apigen.NewApiErr("A deployment must be stopped before it is moved", "deployment_move_not_stopped", http.StatusConflict)
var MoveSystemSpaceErr = apigen.NewApiErr("A deployment cannot be moved into the system space", "deployment_move_system_space", http.StatusBadRequest)
var MoveSystemDeploymentErr = apigen.NewApiErr("A system deployment cannot be moved", "deployment_move_system", http.StatusBadRequest)
var InvalidReferencingPoliciesErr = apigen.NewApiErr("Referencing network policies must contain unique positive IDs", "invalid_referencing_network_policies", http.StatusBadRequest)
var ReferencingPoliciesChangedErr = apigen.NewApiErr("Referencing network policies changed; refresh and try again", "referencing_network_policies_changed", http.StatusConflict)
