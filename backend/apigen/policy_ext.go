package apigen

import (
	"fmt"
	"net/http"
)

var InvalidAuthTokenErr = NewApiErr("Unauthorized", "auth_invalid_token", http.StatusUnauthorized)

// CanAccess reports whether a session with the label may use the route. The
// generated mux hands over the route's ANY_OF list of labels, and a session
// satisfies it when its own label is listed: full for a user that is
// active and account for the session of an
// instance that runs as a service account.
func (p AccessPolicy) CanAccess(label string) error {
	switch p.PolicyType {
	case AccessPolicyType_NO_AUTH, AccessPolicyType_OPTIONAL_AUTH:
		return nil
	case AccessPolicyType_ANY_OF:
		for _, accepted := range p.Scopes {
			if accepted == label {
				return nil
			}
		}
		return NewApiErr("Unauthorized", fmt.Sprintf("access denied: a session with the label %q cannot use this route", label), http.StatusForbidden)
	default:
		return NewApiErr("Unauthorized", fmt.Sprintf("unsuppored access policy type: %v", p.PolicyType), http.StatusForbidden)
	}
}
