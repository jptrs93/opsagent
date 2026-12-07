package authz

import (
	"fmt"
	"regexp"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var nameRe = regexp.MustCompile(`^[a-z][a-z0-9_]*$`)

const maxNameLen = 64

type invalidError struct{ msg string }

func (e *invalidError) Error() string { return e.msg }

func (e *invalidError) Is(target error) bool { return target == ErrInvalid }

func Invalidf(format string, args ...any) error {
	return &invalidError{msg: fmt.Sprintf(format, args...)}
}

func validateTemplateName(name string) error {
	if name == "" || len(name) > maxNameLen || !nameRe.MatchString(name) {
		return Invalidf("authz: invalid grant template name %q", name)
	}
	return nil
}

func validVerb(v apigen.AuthzVerb) bool {
	return v >= apigen.AuthzVerb_AUTHZ_VERB_CREATE && v <= apigen.AuthzVerb_AUTHZ_VERB_RUN_AS
}

func validEntityKind(v apigen.AuthzEntityKind) bool {
	return v >= apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE && v <= apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT
}

func validArgumentKind(v apigen.AuthzArgumentKind) bool {
	return v >= apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION && v <= apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_REF
}

func validSpaceID(v uint64) bool { return v <= 65535 }

func validEntityRef(ref apigen.AuthzEntityRef) bool {
	_, id, ok := EntityRefTarget(ref)
	return ok && id > 0
}

func validateVerbs(vs []apigen.AuthzVerb) error {
	for _, v := range vs {
		if !validVerb(v) {
			return Invalidf("invalid value %d", v)
		}
	}
	return nil
}

func validateSpaces(ids []uint64) error {
	for _, v := range ids {
		if !validSpaceID(v) {
			return Invalidf("invalid value %d", v)
		}
	}
	return nil
}

func validateEntityKinds(ks []apigen.AuthzEntityKind) error {
	for _, v := range ks {
		if !validEntityKind(v) {
			return Invalidf("invalid value %d", v)
		}
	}
	return nil
}

func validateEntityRefs(refs []apigen.AuthzEntityRef) error {
	for _, ref := range refs {
		if !validEntityRef(ref) {
			return Invalidf("invalid entity ref")
		}
	}
	return nil
}

// namedRefs refuses an entity ref that names no entity: a deployment with
// no id. at is the place of the list.
func namedRefs(refs []apigen.AuthzEntityRef, at apigen.At) error {
	for i, ref := range refs {
		if !validEntityRef(ref) {
			return apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, Invalidf("invalid entity ref"), at.I(i).F(1).Alt(2))
		}
	}
	return nil
}

func selectorRefs(sel *apigen.AuthzEntityRefSelector, at apigen.At) error {
	if err := namedRefs(sel.ExactEntityRefs.Value.Values, at.F(1)); err != nil {
		return err
	}
	return namedRefs(sel.AllEntityRefsExcluding.Value.Values, at.F(2))
}

// grantRefs is the entity refs of a grant: those of its rule, or those it
// binds to the arguments of its template.
func grantRefs(g *apigen.AuthzGrant) error {
	source := apigen.At{}.F(6)
	switch v := g.Grant.Value; {
	case v.Rule != nil:
		return selectorRefs(&v.Rule.Selector.EntityRefs, source.Alt(1).F(2).F(4))
	case v.Template != nil:
		for i := range v.Template.Args {
			if refs := v.Template.Args[i].Values.Value.EntityRefs; refs != nil {
				if err := namedRefs(refs.Values, source.Alt(2).F(2).I(i).F(2).Alt(4).F(1)); err != nil {
					return err
				}
			}
		}
	}
	return nil
}

// templateRefs is the entity refs the rules of a template state.
func templateRefs(t *apigen.AuthzGrantTemplate) error {
	for i := range t.Spec.Rules {
		if sel := t.Spec.Rules[i].Selector.EntityRefs.Value.Selector; sel != nil {
			if err := selectorRefs(sel, apigen.At{}.F(4).F(2).I(i).F(2).F(4).Alt(2)); err != nil {
				return err
			}
		}
	}
	return nil
}

func oneOfTwo(exact, allExcluding bool, exactLen int) error {
	switch {
	case exact == allExcluding:
		return Invalidf("selector must set exactly one of exact and all_excluding")
	case exact && exactLen == 0:
		return Invalidf("selector matches nothing")
	}
	return nil
}

func validatePermissionSelector(sel apigen.AuthzPermissionSelector) error {
	if err := oneOfTwo(sel.ExactVerbs.Present, sel.AllVerbsExcluding.Present, len(sel.ExactVerbs.Value.Values)); err != nil {
		return err
	}
	if err := validateVerbs(sel.ExactVerbs.Value.Values); err != nil {
		return err
	}
	return validateVerbs(sel.AllVerbsExcluding.Value.Values)
}

func validateSpaceSelector(sel apigen.AuthzSpaceSelector) error {
	if err := oneOfTwo(sel.ExactSpaces.Present, sel.AllSpacesExcluding.Present, len(sel.ExactSpaces.Value.Values)); err != nil {
		return err
	}
	if err := validateSpaces(sel.ExactSpaces.Value.Values); err != nil {
		return err
	}
	return validateSpaces(sel.AllSpacesExcluding.Value.Values)
}

func validateEntityTypeSelector(sel apigen.AuthzEntityTypeSelector) error {
	if err := oneOfTwo(sel.ExactEntityTypes.Present, sel.AllEntityTypesExcluding.Present, len(sel.ExactEntityTypes.Value.Values)); err != nil {
		return err
	}
	if err := validateEntityKinds(sel.ExactEntityTypes.Value.Values); err != nil {
		return err
	}
	return validateEntityKinds(sel.AllEntityTypesExcluding.Value.Values)
}

func validateEntityRefSelector(sel apigen.AuthzEntityRefSelector) error {
	if err := oneOfTwo(sel.ExactEntityRefs.Present, sel.AllEntityRefsExcluding.Present, len(sel.ExactEntityRefs.Value.Values)); err != nil {
		return err
	}
	if err := validateEntityRefs(sel.ExactEntityRefs.Value.Values); err != nil {
		return err
	}
	return validateEntityRefs(sel.AllEntityRefsExcluding.Value.Values)
}

func validateSelector(sel apigen.AuthzSelector) error {
	if err := validateSpaceSelector(sel.Spaces); err != nil {
		return fmt.Errorf("spaces: %w", err)
	}
	if err := validateEntityTypeSelector(sel.EntityTypes); err != nil {
		return fmt.Errorf("entity_types: %w", err)
	}
	if err := validateEntityRefSelector(sel.EntityRefs); err != nil {
		return fmt.Errorf("entity_refs: %w", err)
	}
	if err := validatePermissionSelector(sel.Permissions); err != nil {
		return fmt.Errorf("permissions: %w", err)
	}
	return nil
}

func validateEffect(e apigen.AuthzEffect) error {
	if e.Value.Validate() != nil {
		return Invalidf("effect must be exactly one of allow and deny")
	}
	return nil
}

func isDeny(e apigen.AuthzEffect) bool { return e.Value.Deny != nil }

// The access carve-out protects the repair path from denies; an allow that
// targets access only adds, so it is not restricted.
func deniesAccess(e apigen.AuthzEffect, sel apigen.AuthzEntityTypeSelector) bool {
	return isDeny(e) && slices.Contains(sel.ExactEntityTypes.Value.Values, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS)
}

func validateRule(r *apigen.AuthzRule) error {
	if r == nil {
		return Invalidf("rule is empty")
	}
	if err := validateEffect(r.Effect); err != nil {
		return err
	}
	if err := validateSelector(r.Selector); err != nil {
		return err
	}
	if deniesAccess(r.Effect, r.Selector.EntityTypes) {
		return Invalidf("rules cannot deny the access entity")
	}
	return nil
}

func validateGrantName(name string) error {
	if name == "" || len(name) > maxNameLen || !nameRe.MatchString(name) {
		return Invalidf("authz: invalid grant name %q", name)
	}
	return nil
}

func validateUserSelector(sel apigen.AuthzUserSelector) error {
	set := 0
	for _, present := range []bool{sel.ExactUsers.Present, sel.AllUsersExcluding.Present, sel.ExactServiceAccounts.Present} {
		if present {
			set++
		}
	}
	if set != 1 {
		return Invalidf("authz: grant users: the selector must set exactly one of exact_users, all_users_excluding and exact_service_accounts")
	}
	if sel.ExactUsers.Present && len(sel.ExactUsers.Value.Values) == 0 || sel.ExactServiceAccounts.Present && len(sel.ExactServiceAccounts.Value.Values) == 0 {
		return Invalidf("authz: grant users: selector matches nothing")
	}
	for _, ids := range [][]uint64{NamedUsers(sel), sel.ExactServiceAccounts.Value.Values} {
		seen := map[uint64]bool{}
		for _, id := range ids {
			if id == 0 || seen[id] {
				return Invalidf("authz: grant users: invalid or repeated id %d", id)
			}
			seen[id] = true
		}
	}
	return nil
}

type argumentUse struct {
	id   uint32
	kind apigen.AuthzArgumentKind
	name string
}

func templateSelectorUses(sel apigen.AuthzTemplateSelector) ([]argumentUse, error) {
	var uses []argumentUse
	switch v := sel.Spaces.Value; {
	case v.Argument != nil:
		uses = append(uses, argumentUse{v.Argument.ArgumentID, apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE, "spaces"})
	case v.Selector != nil:
		if err := validateSpaceSelector(*v.Selector); err != nil {
			return nil, fmt.Errorf("spaces: %w", err)
		}
	default:
		return nil, Invalidf("spaces: selector is missing")
	}
	switch v := sel.EntityTypes.Value; {
	case v.Argument != nil:
		uses = append(uses, argumentUse{v.Argument.ArgumentID, apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_TYPE, "entity_types"})
	case v.Selector != nil:
		if err := validateEntityTypeSelector(*v.Selector); err != nil {
			return nil, fmt.Errorf("entity_types: %w", err)
		}
	default:
		return nil, Invalidf("entity_types: selector is missing")
	}
	switch v := sel.EntityRefs.Value; {
	case v.Argument != nil:
		uses = append(uses, argumentUse{v.Argument.ArgumentID, apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_REF, "entity_refs"})
	case v.Selector != nil:
		if err := validateEntityRefSelector(*v.Selector); err != nil {
			return nil, fmt.Errorf("entity_refs: %w", err)
		}
	default:
		return nil, Invalidf("entity_refs: selector is missing")
	}
	switch v := sel.Permissions.Value; {
	case v.Argument != nil:
		uses = append(uses, argumentUse{v.Argument.ArgumentID, apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION, "permissions"})
	case v.Selector != nil:
		if err := validatePermissionSelector(*v.Selector); err != nil {
			return nil, fmt.Errorf("permissions: %w", err)
		}
	default:
		return nil, Invalidf("permissions: selector is missing")
	}
	return uses, nil
}

func ValidateTemplateSpec(name string, t *apigen.AuthzGrantTemplateSpec) error {
	if err := validateTemplateName(name); err != nil {
		return err
	}
	if t == nil {
		return Invalidf("authz: grant template content is empty")
	}
	declared := make(map[uint32]apigen.AuthzArgumentKind, len(t.Arguments))
	argNames := make(map[string]bool, len(t.Arguments))
	for _, a := range t.Arguments {
		if a.ID == 0 {
			return Invalidf("authz: invalid argument id")
		}
		if _, ok := declared[a.ID]; ok {
			return Invalidf("authz: duplicate argument id %d", a.ID)
		}
		if a.Name == "" || len(a.Name) > maxNameLen || !nameRe.MatchString(a.Name) {
			return Invalidf("authz: invalid argument name %q", a.Name)
		}
		if argNames[a.Name] {
			return Invalidf("authz: duplicate argument name %q", a.Name)
		}
		if !validArgumentKind(a.Kind) {
			return Invalidf("authz: argument %d has an invalid kind", a.ID)
		}
		declared[a.ID] = a.Kind
		argNames[a.Name] = true
	}
	if len(t.Rules) == 0 {
		return Invalidf("authz: at least one rule is required")
	}
	used := make(map[uint32]bool, len(declared))
	for i := range t.Rules {
		rule := &t.Rules[i]
		if err := validateEffect(rule.Effect); err != nil {
			return fmt.Errorf("authz: rule %d: %w", i, err)
		}
		uses, err := templateSelectorUses(rule.Selector)
		if err != nil {
			return fmt.Errorf("authz: rule %d %w", i, err)
		}
		for _, u := range uses {
			kind, ok := declared[u.id]
			if !ok {
				return Invalidf("authz: rule %d %s: undeclared argument %d", i, u.name, u.id)
			}
			if kind != u.kind {
				return Invalidf("authz: rule %d %s: argument %d is declared with another kind", i, u.name, u.id)
			}
			used[u.id] = true
		}
		if s := rule.Selector.EntityTypes.Value.Selector; s != nil && deniesAccess(rule.Effect, *s) {
			return Invalidf("authz: rule %d: rules cannot deny the access entity", i)
		}
	}
	for id := range declared {
		if !used[id] {
			return Invalidf("authz: argument %d is declared but unused", id)
		}
	}
	return nil
}

func denyEntityTypeArguments(t *apigen.AuthzGrantTemplateSpec) map[uint32]bool {
	out := make(map[uint32]bool)
	for i := range t.Rules {
		rule := &t.Rules[i]
		if a := rule.Selector.EntityTypes.Value.Argument; a != nil && isDeny(rule.Effect) {
			out[a.ArgumentID] = true
		}
	}
	return out
}

func validateBindingValues(kind apigen.AuthzArgumentKind, v apigen.AuthzArgumentValuesValueOneof) error {
	switch kind {
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION:
		if v.Permissions == nil {
			return Invalidf("requires permission values")
		}
		if len(v.Permissions.Values) == 0 {
			return Invalidf("requires values")
		}
		return validateVerbs(v.Permissions.Values)
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE:
		if v.Spaces == nil {
			return Invalidf("requires space values")
		}
		if len(v.Spaces.Values) == 0 {
			return Invalidf("requires values")
		}
		return validateSpaces(v.Spaces.Values)
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_TYPE:
		if v.EntityTypes == nil {
			return Invalidf("requires entity type values")
		}
		if len(v.EntityTypes.Values) == 0 {
			return Invalidf("requires values")
		}
		return validateEntityKinds(v.EntityTypes.Values)
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_REF:
		if v.EntityRefs == nil {
			return Invalidf("requires entity ref values")
		}
		if len(v.EntityRefs.Values) == 0 {
			return Invalidf("requires values")
		}
		return validateEntityRefs(v.EntityRefs.Values)
	}
	return Invalidf("invalid kind")
}

// bindsKind reports whether the values of a binding are of the kind of
// the argument.
func bindsKind(kind apigen.AuthzArgumentKind, v apigen.AuthzArgumentValuesValueOneof) bool {
	switch kind {
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION:
		return v.Permissions != nil
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE:
		return v.Spaces != nil
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_TYPE:
		return v.EntityTypes != nil
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_REF:
		return v.EntityRefs != nil
	}
	return false
}

// validateArgs is the laws of the bindings of a grant made from the
// template. at is the place of the bindings in the grant. The values of a
// binding are checked by ValidateSource and by the value check of a grant.
func validateArgs(t *apigen.AuthzGrantTemplate, bindings []apigen.AuthzArgumentBinding, at apigen.At) error {
	if len(t.Spec.Arguments) == 0 {
		if len(bindings) != 0 {
			return apigen.Breaks(apigen.LawAuthzTemplateGrantEveryBindingDeclared, Invalidf("authz: grant template %s takes no arguments", t.Name), at)
		}
		return nil
	}
	declared := make(map[uint32]apigen.AuthzArgumentKind, len(t.Spec.Arguments))
	for _, a := range t.Spec.Arguments {
		declared[a.ID] = a.Kind
	}
	denyKinds := denyEntityTypeArguments(&t.Spec)
	seen := make(map[uint32]bool, len(bindings))
	for i := range bindings {
		b := &bindings[i]
		if b.ArgumentID == 0 {
			return Invalidf("authz: binding is missing an argument id")
		}
		if seen[b.ArgumentID] {
			return apigen.Breaks(apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce, Invalidf("authz: duplicate binding for argument %d", b.ArgumentID), at.I(i).F(1))
		}
		kind, ok := declared[b.ArgumentID]
		if !ok {
			return apigen.Breaks(apigen.LawAuthzTemplateGrantEveryBindingDeclared, Invalidf("authz: grant template %s has no argument %d", t.Name, b.ArgumentID), at.I(i).F(1))
		}
		if !bindsKind(kind, b.Values.Value) {
			err := fmt.Errorf("authz: argument %d: %w", b.ArgumentID, validateBindingValues(kind, b.Values.Value))
			return apigen.Breaks(apigen.LawAuthzTemplateGrantBindingTypesMatch, err, at.I(i).F(2))
		}
		if denyKinds[b.ArgumentID] {
			if access := slices.Index(b.Values.Value.EntityTypes.Values, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS); access >= 0 {
				return apigen.Breaks(apigen.LawAuthzTemplateGrantCannotDenyAccess, Invalidf("authz: argument %d: rules cannot deny the access entity", b.ArgumentID), at.I(i).F(2).Alt(3).F(1).I(access))
			}
		}
		seen[b.ArgumentID] = true
	}
	if len(seen) != len(declared) {
		return apigen.Breaks(apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce, Invalidf("authz: grant template %s requires bindings for all %d arguments", t.Name, len(declared)), at)
	}
	return nil
}
