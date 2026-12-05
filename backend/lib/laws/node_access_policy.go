package laws

import (
	"bytes"
	"fmt"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
)

var NodeAccessPolicyInvalidErr = apigen.NewApiErr("Invalid node access policy", "invalid_node_access_policy", http.StatusBadRequest)
var NodeAccessPolicyNotFoundErr = apigen.NewApiErr("Node access policy not found", "node_access_policy_not_found", http.StatusNotFound)
var NodeAccessPolicyVersionConflictErr = apigen.NewApiErr("Node access policy was modified concurrently", "node_access_policy_version_conflict", http.StatusConflict)
var NodeAccessPolicyDuplicateNameErr = apigen.NewApiErr("A node access policy with this name already exists", "node_access_policy_duplicate_name", http.StatusConflict)
var NodeAccessPolicySpaceNotFoundErr = apigen.NewApiErr("Node access policy names a space that does not exist", "node_access_policy_space_not_found", http.StatusNotFound)
var NodeAccessPolicyNodeNotFoundErr = apigen.NewApiErr("Node access policy names a node that does not exist", "node_access_policy_node_not_found", http.StatusNotFound)
var NodeAccessPolicyPlacementsInUseErr = apigen.NewApiErr("Node access policies must keep every placed deployment allowed", "node_access_policy_placements_in_use", http.StatusConflict)
var NodeAccessPolicyBuiltinErr = apigen.NewApiErr("A built-in node access policy can only be enabled or disabled", "node_access_policy_builtin", http.StatusConflict)
var NodeAccessPolicyAlwaysEnabledErr = apigen.NewApiErr("This built-in node access policy cannot be disabled", "node_access_policy_always_enabled", http.StatusConflict)

func nodeAccessPolicyInvalidf(format string, args ...any) error {
	e := NodeAccessPolicyInvalidErr
	e.DisplayErr = "Invalid node access policy: " + fmt.Sprintf(format, args...)
	return e
}

func NormalizeNodeAccessPolicy(policy *apigen.NodeAccessPolicy) error {
	if err := nodeaccess.Normalize(policy); err != nil {
		return nodeAccessPolicyInvalidf("%s", err)
	}
	return nil
}

// RequireNormalNodeAccessPolicy refuses a policy that NormalizeNodeAccessPolicy would change: a write states
// the policy as it is stored.
func RequireNormalNodeAccessPolicy(policy *apigen.NodeAccessPolicy) error {
	stated, err := policy.EncodeChecked()
	if err != nil {
		return nodeAccessPolicyInvalidf("%s", err)
	}
	normal, err := apigen.DecodeNodeAccessPolicy(stated)
	if err != nil {
		return err
	}
	if err := NormalizeNodeAccessPolicy(normal); err != nil {
		return err
	}
	if !bytes.Equal(normal.Encode(), stated) {
		return nodeAccessPolicyInvalidf("the name has surrounding space, or a list is not in canonical form")
	}
	return nil
}
