package authz

import (
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type invalidError struct{ msg string }

func (e *invalidError) Error() string { return e.msg }

func (e *invalidError) Is(target error) bool { return target == ErrInvalid }

func Invalidf(format string, args ...any) error {
	return &invalidError{msg: fmt.Sprintf(format, args...)}
}

func ValidateTemplateSpec(name string, t *apigen.AuthzGrantTemplateSpec) error {
	e := apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AuthzGrantTemplate: &apigen.AuthzGrantTemplate{Name: name, Spec: *t}}}
	if checked := e.CheckValue(); !checked.OK() {
		return Invalidf("authz: invalid grant template %q", name)
	}
	return nil
}

func bindsKind(k apigen.AuthzArgumentKind, v apigen.AuthzArgumentValuesValueOneof) bool {
	switch k {
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE:
		return v.Spaces != nil
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_DEPLOYMENT:
		return v.Deployments != nil
	case apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SERVICE_ACCOUNT:
		return v.ServiceAccounts != nil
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
			err := Invalidf("authz: wrong values for argument %d", b.ArgumentID)
			return apigen.Breaks(apigen.LawAuthzTemplateGrantBindingTypesMatch, err, at.I(i).F(2))
		}
		seen[b.ArgumentID] = true
	}
	if len(seen) != len(declared) {
		return apigen.Breaks(apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce, Invalidf("authz: grant template %s requires bindings for all %d arguments", t.Name, len(declared)), at)
	}
	return nil
}
