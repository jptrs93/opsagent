package laws

// Package spacedomainpolicies stores the cluster's space domain policies and
// keeps them consistent with the ingress routes deployments already hold: a
// policy write that would leave a route unpermitted is refused, for the
// current version of a deployment and for a version an instance still runs.

import (
	"bytes"
	"fmt"
	"net/http"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
)

var SpaceDomainPolicyInvalidErr = apigen.NewApiErr("Invalid domain policy", "invalid_space_domain_policy", http.StatusBadRequest)
var SpaceDomainPolicyNotFoundErr = apigen.NewApiErr("Domain policy not found", "space_domain_policy_not_found", http.StatusNotFound)
var SpaceDomainPolicyVersionConflictErr = apigen.NewApiErr("Domain policy was modified concurrently", "space_domain_policy_version_conflict", http.StatusConflict)
var SpaceDomainPolicyDuplicateNameErr = apigen.NewApiErr("A domain policy with this name already exists", "space_domain_policy_duplicate_name", http.StatusConflict)
var SpaceDomainPolicySpaceNotFoundErr = apigen.NewApiErr("Domain policy names a space that does not exist", "space_domain_policy_space_not_found", http.StatusNotFound)
var SpaceDomainPolicyRoutesInUseErr = apigen.NewApiErr("Domain policies must keep every published hostname allowed", "space_domain_policy_routes_in_use", http.StatusConflict)

func spaceDomainPolicyInvalidf(format string, args ...any) error {
	e := SpaceDomainPolicyInvalidErr
	e.DisplayErr = "Invalid domain policy: " + fmt.Sprintf(format, args...)
	return e
}

// NormalizeSpaceDomainPolicy checks the policy's shape and puts its lists in canonical form.
func NormalizeSpaceDomainPolicy(policy *apigen.SpaceDomainPolicy) error {
	policy.Name = strings.TrimSpace(policy.Name)
	if policy.Name == "" || len(policy.Name) > 64 {
		return spaceDomainPolicyInvalidf("name must be 1 to 64 characters")
	}
	if err := domainpolicy.Normalize(&policy.Rule); err != nil {
		return spaceDomainPolicyInvalidf("%s", err)
	}
	return nil
}

// RequireNormalSpaceDomainPolicy refuses a policy that NormalizeSpaceDomainPolicy would change: a write states
// the policy as it is stored.
func RequireNormalSpaceDomainPolicy(policy *apigen.SpaceDomainPolicy) error {
	stated, err := policy.EncodeChecked()
	if err != nil {
		return spaceDomainPolicyInvalidf("%s", err)
	}
	normal, err := apigen.DecodeSpaceDomainPolicy(stated)
	if err != nil {
		return err
	}
	if err := NormalizeSpaceDomainPolicy(normal); err != nil {
		return err
	}
	if !bytes.Equal(normal.Encode(), stated) {
		return spaceDomainPolicyInvalidf("the name has surrounding space, or a list is not in canonical form")
	}
	return nil
}
