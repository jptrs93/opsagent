package authz

import (
	"errors"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func refusalTemplate() *apigen.AuthzGrantTemplate {
	t := *BuiltinTemplates()[1]
	t.ID, t.Builtin = 3, false
	t.Spec.Arguments = append(t.Spec.Arguments, apigen.AuthzTemplateArgument{ID: 2, Name: "deployments", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_DEPLOYMENT})
	t.Spec.Rules[0].Kind.Value.Deployment.Scope.Value.Argument = &apigen.AuthzArgument{ArgumentID: 2}
	return &t
}
func spacesBinding(argument uint32, ids ...uint64) apigen.AuthzArgumentBinding {
	return apigen.AuthzArgumentBinding{ArgumentID: argument, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{Spaces: &apigen.AuthzSpaceValues{Values: ids}}}}
}

func deploymentBinding(argument uint32, ids ...uint64) apigen.AuthzArgumentBinding {
	var b apigen.AuthzArgumentBinding
	b.ArgumentID = argument
	b.Values.Value.Deployments = &apigen.AuthzDeploymentValues{Values: ids}
	return b
}
func boundGrant(templateID uint64, args ...apigen.AuthzArgumentBinding) *apigen.AuthzGrant {
	return &apigen.AuthzGrant{ID: 8, Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: templateID, Args: args}}}}
}

func TestARefusalOfTheBindingsOfAGrantStatesItsLawAndPlace(t *testing.T) {
	access := apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
	held := Held{Templates: map[uint64]*apigen.AuthzGrantTemplate{3: refusalTemplate()}}
	args := apigen.At{}.F(6).Alt(2).F(2)
	for _, tc := range []struct {
		name  string
		grant *apigen.AuthzGrant
		law   apigen.Law
		at    apigen.At
	}{
		{"an argument bound twice", boundGrant(3, spacesBinding(1, 4), spacesBinding(1, 5), deploymentBinding(2, 8)), apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce, args.I(1).F(1)},
		{"an argument not bound", boundGrant(3, spacesBinding(1, 4)), apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce, args},
		{"an argument the template does not declare", boundGrant(3, spacesBinding(1, 4), deploymentBinding(2, 8), spacesBinding(9, 4)), apigen.LawAuthzTemplateGrantEveryBindingDeclared, args.I(2).F(1)},
		{"values of another kind", boundGrant(3, deploymentBinding(1, 8), deploymentBinding(2, 8)), apigen.LawAuthzTemplateGrantBindingTypesMatch, args.I(0).F(2)},
	} {
		err := held.ValidateSource(&tc.grant.Grant)
		var law *apigen.LawError
		if !errors.As(err, &law) || law.Law != tc.law || !errors.Is(err, ErrInvalid) {
			t.Errorf("%s: refusal = %v, want the law %v with ErrInvalid as its cause", tc.name, err, tc.law)
			continue
		}
		if want := tc.at.Path(); len(law.Paths) != 1 || !slices.EqualFunc(law.Paths[0].Steps, want.Steps, func(a, b apigen.PathStep) bool { return a.Kind == b.Kind && a.N == b.N }) {
			t.Errorf("%s: paths = %v, want %v", tc.name, law.Paths, want)
		}
	}
	if err := held.ValidateSource(&boundGrant(3, spacesBinding(1), deploymentBinding(2, 8)).Grant); err == nil || errors.As(err, new(*apigen.LawError)) {
		t.Errorf("a binding with no values = %v, want a refusal with no law: the value check states it", err)
	}

	err := held.ValidateSource(&boundGrant(4).Grant)
	var missing *apigen.AccessError
	if !errors.As(err, &missing) || !errors.Is(err, ErrNotFound) || missing.Verb != apigen.AuthzVerb_AUTHZ_VERB_VIEW || missing.Kind != access || len(missing.Paths) != 1 {
		t.Errorf("a grant of a template that does not exist = %v, want no access to it", err)
	}

}
