package authz

import (
	"errors"
	"fmt"
	"maps"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// Held is the grant templates and the grants a rule of a write reads: the
// ones the engine holds, or those with a write laid over them. Approved is
// the users a grant for every user selects: the ones that are active or in
// recovery.
type Held struct {
	Templates map[uint64]*apigen.AuthzGrantTemplate
	Grants    map[uint64]*apigen.AuthzGrant
	Approved  map[uint64]struct{}
}

// With is the held templates and grants after one entity is written. A nil
// entity is a delete.
func (h Held) With(templates map[uint64]*apigen.AuthzGrantTemplate, grants map[uint64]*apigen.AuthzGrant) Held {
	out := Held{Templates: maps.Clone(h.Templates), Grants: maps.Clone(h.Grants), Approved: maps.Clone(h.Approved)}
	for id, t := range templates {
		if t == nil {
			delete(out.Templates, id)
		} else {
			out.Templates[id] = t
		}
	}
	for id, g := range grants {
		if g == nil {
			delete(out.Grants, id)
		} else {
			out.Grants[id] = g
		}
	}
	return out
}

func (h Held) SortedGrants() []*apigen.AuthzGrant {
	out := make([]*apigen.AuthzGrant, 0, len(h.Grants))
	for _, g := range h.Grants {
		out = append(out, g)
	}
	sortByID(out, func(g *apigen.AuthzGrant) uint64 { return g.ID })
	return out
}

// Rules is the access rules of the held grants.
func (h Held) Rules() *Rules { return NewRules(h.Templates, h.SortedGrants(), h.Approved) }

// GivesAdmin reports whether a grant that is enabled lets an approved user
// give grants. A grant that selects service accounts is not one: an account
// has no way in of its own. A grant that names users names approved ones,
// and a grant for every user gives it when an approved user is not among
// the ones it leaves out.
func (h Held) GivesAdmin() bool {
	rules := h.Rules()
	for _, g := range h.Grants {
		if !g.Disabled && !g.Users.ExactServiceAccounts.Present && rules.grantMatches(g, AdminAccess, false) && h.selectsAUser(g) {
			return true
		}
	}
	return false
}

func (h Held) selectsAUser(g *apigen.AuthzGrant) bool {
	if !g.Users.AllUsersExcluding.Present {
		return true
	}
	for id := range h.Approved {
		if !slices.Contains(g.Users.AllUsersExcluding.Value.Values, id) {
			return true
		}
	}
	return false
}

// LastAdmin reports whether a write takes the last grant that lets a user
// give grants: before it one did, and after it none does.
func LastAdmin(before, after Held) bool { return before.GivesAdmin() && !after.GivesAdmin() }

// ValidateGrant is the rules of a grant that read the grant alone.
func ValidateGrant(g *apigen.AuthzGrant) error {
	src := &g.Grant
	if src.Value.Validate() != nil {
		return Invalidf("authz: grant must set exactly one of template and rule")
	}
	if src.Value.Rule != nil {
		if err := validateRule(src.Value.Rule); err != nil {
			return fmt.Errorf("authz: grant rule: %w", err)
		}
	}
	if g.Name.Present {
		if err := validateGrantName(g.Name.Value); err != nil {
			return err
		}
	}
	return validateUserSelector(g.Users)
}

// ValidateSource is the rules of the source of a grant, for a caller that
// makes a grant outside a write: a rule is valid, and a template exists and
// takes the arguments with their values.
func (h Held) ValidateSource(src *apigen.AuthzGrantSource) error {
	if src.Value.Validate() != nil {
		return Invalidf("authz: grant must set exactly one of template and rule")
	}
	if src.Value.Rule != nil {
		if err := validateRule(src.Value.Rule); err != nil {
			return fmt.Errorf("authz: grant rule: %w", err)
		}
	}
	if err := h.ValidateBindings(src); err != nil {
		return err
	}
	if tg := src.Value.Template; tg != nil {
		t := h.Templates[tg.TemplateID]
		for i := range tg.Args {
			b := &tg.Args[i]
			declared := slices.IndexFunc(t.Spec.Arguments, func(a apigen.AuthzTemplateArgument) bool { return a.ID == b.ArgumentID })
			if err := validateBindingValues(t.Spec.Arguments[declared].Kind, b.Values.Value); err != nil {
				return fmt.Errorf("authz: argument %d: %w", b.ArgumentID, err)
			}
		}
	}
	return nil
}

// ValidateBindings is the rules of a grant made from a template that read
// the template: it exists, and it takes the bindings. A refusal names its
// place in the grant.
func (h Held) ValidateBindings(src *apigen.AuthzGrantSource) error {
	tg := src.Value.Template
	if tg == nil {
		return nil
	}
	at := apigen.At{}.F(6).Alt(2)
	t := h.Templates[tg.TemplateID]
	if t == nil {
		return apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS,
			fmt.Errorf("authz: grant template %d: %w", tg.TemplateID, ErrNotFound), at.F(1))
	}
	return validateArgs(t, tg.Args, at.F(2))
}

// ValidateGrantChange is the rules on the change of a grant: a built-in
// grant is made and changed by the primary alone, and an entity ref of the
// grant names an entity. A nil before is a create and a nil after a delete.
func ValidateGrantChange(before, after *apigen.AuthzGrant) error {
	none := apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE
	switch {
	case before == nil:
		if after.Builtin != none {
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_BUILTIN_STATED, ErrBuiltinGrant)
		}
	case after == nil:
		if before.Builtin != none {
			return apigen.Breaks(apigen.LawAuthzGrantBuiltinUndeletable, ErrBuiltinGrant)
		}
	case before.Builtin != after.Builtin:
		return apigen.Breaks(apigen.LawAuthzGrantFixedAfterCreation, ErrBuiltinGrant, apigen.At{}.F(4))
	case before.Builtin != none:
		return apigen.Breaks(apigen.LawAuthzGrantBuiltinGrantReadOnly, ErrBuiltinGrant)
	}
	if after == nil {
		return nil
	}
	return grantRefs(after)
}

// ValidateTemplate is the rules of a grant template that read it alone.
func ValidateTemplate(t *apigen.AuthzGrantTemplate) error {
	return ValidateTemplateSpec(t.Name, &t.Spec)
}

// ValidateTemplateChange is the rules on the change of a grant template: a
// built-in template is made and changed by the primary alone, and an entity
// ref of a rule names an entity.
func ValidateTemplateChange(before, after *apigen.AuthzGrantTemplate) error {
	switch {
	case before == nil:
		if after.Builtin {
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_BUILTIN_STATED, ErrBuiltin)
		}
	case after == nil:
		if before.Builtin {
			return apigen.Breaks(apigen.LawAuthzGrantTemplateBuiltinUndeletable, ErrBuiltin)
		}
	case before.Builtin != after.Builtin:
		return apigen.Breaks(apigen.LawAuthzGrantTemplateFixedAfterCreation, ErrBuiltin, apigen.At{}.F(3))
	case before.Builtin:
		return apigen.Breaks(apigen.LawAuthzGrantTemplateBuiltinReadOnly, ErrBuiltin)
	}
	if after == nil {
		return nil
	}
	return templateRefs(after)
}

// ValidateTemplateUse refuses a template that a grant made from it no longer
// fits. The refusal states the law of the bindings and no place: the
// bindings are in the grant, which the write does not name.
func (h Held) ValidateTemplateUse(t *apigen.AuthzGrantTemplate) error {
	for _, g := range h.SortedGrants() {
		tg := g.Grant.Value.Template
		if tg == nil || tg.TemplateID != t.ID {
			continue
		}
		if err := validateArgs(t, tg.Args, apigen.At{}); err != nil {
			err = fmt.Errorf("authz: update would invalidate grant %d: %w", g.ID, err)
			var law *apigen.LawError
			if errors.As(err, &law) {
				return apigen.Breaks(law.Law, err)
			}
			return err
		}
	}
	return nil
}

// GrantNameTaken reports whether another grant has the name of g.
func (h Held) GrantNameTaken(g *apigen.AuthzGrant) bool {
	if !g.Name.Present {
		return false
	}
	for _, other := range h.Grants {
		if other.ID != g.ID && other.Name.Present && other.Name.Value == g.Name.Value {
			return true
		}
	}
	return false
}

// TemplateNameTaken reports whether another template has the name.
func (h Held) TemplateNameTaken(name string, id uint64) bool {
	for _, other := range h.Templates {
		if other.ID != id && other.Name == name {
			return true
		}
	}
	return false
}

// TemplateInUse reports whether a grant is made from the template.
func (h Held) TemplateInUse(id uint64) bool {
	for _, g := range h.Grants {
		if tg := g.Grant.Value.Template; tg != nil && tg.TemplateID == id {
			return true
		}
	}
	return false
}

// UserNotApproved is the refusal of a grant that names, among the users it
// applies to, a user who followed an invite and was not approved.
func UserNotApproved(id uint64) error { return Invalidf("authz: user %d is not approved", id) }

// UserMissing is the refusal of a grant that names a user that does not
// exist.
func UserMissing(id uint64) error { return Invalidf("authz: user %d does not exist", id) }

// NamedUsers is the users the selector of a grant names.
func NamedUsers(sel apigen.AuthzUserSelector) []uint64 {
	return append(append([]uint64(nil), sel.ExactUsers.Value.Values...), sel.AllUsersExcluding.Value.Values...)
}
