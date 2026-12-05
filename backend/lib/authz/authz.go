// Package authz is the access rules of a cluster as functions of the grants
// and the grant templates: who holds which permission, and what a grant and
// a template must be. It reads no store.
package authz

import (
	"errors"
	"fmt"
	"slices"
	"sort"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var (
	ErrNotFound        = errors.New("authz: not found")
	ErrBuiltin         = errors.New("authz: builtin grant template is read-only")
	ErrNameTaken       = errors.New("authz: grant template name already in use")
	ErrTemplateInUse   = errors.New("authz: grant template is referenced by grants")
	ErrInvalid         = errors.New("authz: invalid")
	ErrLastAdmin       = errors.New("authz: cannot remove the last access-managing grant")
	ErrBuiltinGrant    = errors.New("authz: builtin grant is read-only")
	ErrGrantNameTaken  = errors.New("authz: grant name already in use")
	ErrVersionConflict = errors.New("authz: grant was modified concurrently")
)

// AdminAccess is what makes a user a cluster admin: it may give grants.
var AdminAccess = RequestedAccess{
	Verb:       apigen.AuthzVerb_AUTHZ_VERB_CREATE,
	SpaceID:    0,
	EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS,
}

type RequestedAccess struct {
	Verb       apigen.AuthzVerb
	SpaceID    uint64
	EntityType apigen.AuthzEntityKind
	EntityID   uint64
	Delegated  bool
}

func GrantSelects(g *apigen.AuthzGrant, userID uint64) bool {
	if g.Users.AllUsersExcluding.Present {
		return !slices.Contains(g.Users.AllUsersExcluding.Value.Values, userID)
	}
	return slices.Contains(g.Users.ExactUsers.Value.Values, userID)
}

func CloneTemplate(rec *apigen.AuthzGrantTemplate) *apigen.AuthzGrantTemplate {
	c, err := apigen.DecodeAuthzGrantTemplate(rec.Encode())
	if err != nil {
		panic(fmt.Sprintf("authz: clone grant template: %v", err))
	}
	return c
}

func CloneTemplateSpec(t *apigen.AuthzGrantTemplateSpec) apigen.AuthzGrantTemplateSpec {
	c, err := apigen.DecodeAuthzGrantTemplateSpec(t.Encode())
	if err != nil {
		panic(fmt.Sprintf("authz: clone grant template spec: %v", err))
	}
	return *c
}

func CloneGrant(g *apigen.AuthzGrant) *apigen.AuthzGrant {
	c, err := apigen.DecodeAuthzGrant(g.Encode())
	if err != nil {
		panic(fmt.Sprintf("authz: clone grant: %v", err))
	}
	return c
}

func cloneRule(r *apigen.AuthzRule) apigen.AuthzRule {
	c, err := apigen.DecodeAuthzRule(r.Encode())
	if err != nil {
		panic(fmt.Sprintf("authz: clone rule: %v", err))
	}
	return *c
}

func sortByID[T any](items []T, id func(T) uint64) {
	sort.Slice(items, func(i, j int) bool { return id(items[i]) < id(items[j]) })
}
