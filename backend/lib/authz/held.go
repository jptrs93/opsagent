package authz

import (
	"fmt"
	"maps"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// Held is the grant templates and the grants a rule of a write reads: the
// ones the engine holds, or those with a write laid over them.
type Held struct {
	Templates map[uint64]*apigen.AuthzGrantTemplate
	Grants    map[uint64]*apigen.AuthzGrant
}

// With is the held templates and grants after one entity is written. A nil
// entity is a delete.
func (h Held) With(templates map[uint64]*apigen.AuthzGrantTemplate, grants map[uint64]*apigen.AuthzGrant) Held {
	out := Held{Templates: maps.Clone(h.Templates), Grants: maps.Clone(h.Grants)}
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
func (h Held) Rules() *Rules { return NewRules(h.Templates, h.SortedGrants()) }

// GivesAdmin reports whether a grant that is enabled lets its users give
// grants.
func (h Held) GivesAdmin() bool {
	rules := h.Rules()
	for _, g := range h.Grants {
		if !g.Disabled && rules.grantMatches(g, AdminAccess, false) {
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

// ValidateSource is the rules of the source of a grant: a rule is valid, and
// a template exists and takes the arguments.
func (h Held) ValidateSource(src *apigen.AuthzGrantSource) error {
	if src.Value.Validate() != nil {
		return Invalidf("authz: grant must set exactly one of template and rule")
	}
	switch {
	case src.Value.Rule != nil:
		if err := validateRule(src.Value.Rule); err != nil {
			return fmt.Errorf("authz: grant rule: %w", err)
		}
	case src.Value.Template != nil:
		tg := src.Value.Template
		t := h.Templates[tg.TemplateID]
		if t == nil {
			return fmt.Errorf("authz: grant template %d: %w", tg.TemplateID, ErrNotFound)
		}
		if err := validateArgs(t, tg.Args); err != nil {
			return err
		}
	}
	return nil
}

// ValidateGrantChange is the rules on the change of a grant: a built-in
// grant is made and changed by the primary alone. A nil before is a create
// and a nil after a delete.
func ValidateGrantChange(before, after *apigen.AuthzGrant) error {
	none := apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE
	if before != nil && before.Builtin != none || after != nil && after.Builtin != none {
		return ErrBuiltinGrant
	}
	return nil
}

// ValidateTemplate is the rules of a grant template that read it alone.
func ValidateTemplate(t *apigen.AuthzGrantTemplate) error {
	return ValidateTemplateSpec(t.Name, &t.Spec)
}

// ValidateTemplateChange is the rules on the change of a grant template: a
// built-in template is made and changed by the primary alone.
func ValidateTemplateChange(before, after *apigen.AuthzGrantTemplate) error {
	if before != nil && before.Builtin || after != nil && after.Builtin {
		return ErrBuiltin
	}
	return nil
}

// ValidateTemplateUse refuses a template that a grant made from it no longer
// fits.
func (h Held) ValidateTemplateUse(t *apigen.AuthzGrantTemplate) error {
	for _, g := range h.SortedGrants() {
		tg := g.Grant.Value.Template
		if tg == nil || tg.TemplateID != t.ID {
			continue
		}
		if err := validateArgs(t, tg.Args); err != nil {
			return fmt.Errorf("authz: update would invalidate grant %d: %w", g.ID, err)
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

// UserMissing is the refusal of a grant that names a user that does not
// exist.
func UserMissing(id uint64) error { return Invalidf("authz: user %d does not exist", id) }

// NamedUsers is the users the selector of a grant names.
func NamedUsers(sel apigen.AuthzUserSelector) []uint64 {
	return append(append([]uint64(nil), sel.ExactUsers.Value.Values...), sel.AllUsersExcluding.Value.Values...)
}
