package authz

import (
	"errors"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func refusalTemplate() *apigen.AuthzGrantTemplate {
	deny := apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Deny: &apigen.AuthzDeny{}}}
	return &apigen.AuthzGrantTemplate{ID: 3, Name: "limited", Spec: apigen.AuthzGrantTemplateSpec{
		Arguments: []apigen.AuthzTemplateArgument{
			{ID: 1, Name: "space", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE},
			{ID: 2, Name: "kinds", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_TYPE},
		},
		Rules: []apigen.AuthzTemplateRule{{Effect: deny, Selector: apigen.AuthzTemplateSelector{
			Permissions: apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Selector: &apigen.AuthzPermissionSelector{AllVerbsExcluding: apigen.Some(apigen.AuthzVerbList{})}}},
			Spaces:      apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 1}}},
			EntityTypes: apigen.AuthzTemplateEntityTypeSelector{Value: apigen.AuthzTemplateEntityTypeSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 2}}},
			EntityRefs:  apigen.AuthzTemplateEntityRefSelector{Value: apigen.AuthzTemplateEntityRefSelectorValueOneof{Selector: &apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{})}}},
		}}},
	}}
}

func spacesBinding(argument uint32, ids ...uint64) apigen.AuthzArgumentBinding {
	return apigen.AuthzArgumentBinding{ArgumentID: argument, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{Spaces: &apigen.AuthzSpaceValues{Values: ids}}}}
}

func kindsBinding(argument uint32, kinds ...apigen.AuthzEntityKind) apigen.AuthzArgumentBinding {
	return apigen.AuthzArgumentBinding{ArgumentID: argument, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{EntityTypes: &apigen.AuthzEntityValues{Values: kinds}}}}
}

func boundGrant(templateID uint64, args ...apigen.AuthzArgumentBinding) *apigen.AuthzGrant {
	return &apigen.AuthzGrant{ID: 8, Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: templateID, Args: args}}}}
}

func TestARefusalOfTheBindingsOfAGrantStatesItsLawAndPlace(t *testing.T) {
	deployment, access := apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
	held := Held{Templates: map[uint64]*apigen.AuthzGrantTemplate{3: refusalTemplate()}}
	args := apigen.At{}.F(6).Alt(2).F(2)
	for _, tc := range []struct {
		name  string
		grant *apigen.AuthzGrant
		law   apigen.Law
		at    apigen.At
	}{
		{"an argument bound twice", boundGrant(3, spacesBinding(1, 4), spacesBinding(1, 5), kindsBinding(2, deployment)), apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce, args.I(1).F(1)},
		{"an argument not bound", boundGrant(3, spacesBinding(1, 4)), apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce, args},
		{"an argument the template does not declare", boundGrant(3, spacesBinding(1, 4), kindsBinding(2, deployment), spacesBinding(9, 4)), apigen.LawAuthzTemplateGrantEveryBindingDeclared, args.I(2).F(1)},
		{"values of another kind", boundGrant(3, kindsBinding(1, deployment), kindsBinding(2, deployment)), apigen.LawAuthzTemplateGrantBindingTypesMatch, args.I(0).F(2)},
		{"the access kind bound to a deny", boundGrant(3, spacesBinding(1, 4), kindsBinding(2, deployment, access)), apigen.LawAuthzTemplateGrantCannotDenyAccess, args.I(1).F(2).Alt(3).F(1).I(1)},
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
	if err := held.ValidateSource(&boundGrant(3, spacesBinding(1), kindsBinding(2, deployment)).Grant); err == nil || errors.As(err, new(*apigen.LawError)) {
		t.Errorf("a binding with no values = %v, want a refusal with no law: the value check states it", err)
	}

	err := held.ValidateSource(&boundGrant(4).Grant)
	var missing *apigen.AccessError
	if !errors.As(err, &missing) || !errors.Is(err, ErrNotFound) || missing.Verb != apigen.AuthzVerb_AUTHZ_VERB_VIEW || missing.Kind != access || len(missing.Paths) != 1 {
		t.Errorf("a grant of a template that does not exist = %v, want no access to it", err)
	}

	everything := apigen.AuthzSelector{
		Permissions: apigen.AuthzPermissionSelector{AllVerbsExcluding: apigen.Some(apigen.AuthzVerbList{})},
		Spaces:      apigen.AuthzSpaceSelector{AllSpacesExcluding: apigen.Some(apigen.SpaceIdList{})},
		EntityTypes: apigen.AuthzEntityTypeSelector{AllEntityTypesExcluding: apigen.Some(apigen.AuthzEntityKindList{})},
		EntityRefs:  apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{Values: []apigen.AuthzEntityRef{DeploymentRef(5), DeploymentRef(0)}})},
	}
	ofRule := &apigen.AuthzGrant{Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: &apigen.AuthzRule{
		Effect: apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Allow: &apigen.AuthzAllow{}}}, Selector: everything,
	}}}}
	ofTemplate := boundGrant(3, apigen.AuthzArgumentBinding{ArgumentID: 1, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{
		EntityRefs: &apigen.AuthzReferenceValues{Values: []apigen.AuthzEntityRef{DeploymentRef(0)}},
	}}})
	names := refusalTemplate()
	names.Spec.Rules[0].Selector.EntityRefs.Value.Selector.ExactEntityRefs = apigen.Some(apigen.AuthzEntityRefList{Values: []apigen.AuthzEntityRef{DeploymentRef(0)}})
	for name, tc := range map[string]struct {
		err error
		at  apigen.At
	}{
		"a rule":                {ValidateGrantChange(nil, ofRule), apigen.At{}.F(6).Alt(1).F(2).F(4).F(2).I(1).F(1).Alt(2)},
		"a binding":             {ValidateGrantChange(nil, ofTemplate), apigen.At{}.F(6).Alt(2).F(2).I(0).F(2).Alt(4).F(1).I(0).F(1).Alt(2)},
		"a rule of a template":  {ValidateTemplateChange(nil, names), apigen.At{}.F(4).F(2).I(0).F(2).F(4).Alt(2).F(1).I(0).F(1).Alt(2)},
		"a grant that names it": {ValidateGrantChange(ofRule, ofRule), apigen.At{}.F(6).Alt(1).F(2).F(4).F(2).I(1).F(1).Alt(2)},
	} {
		var none *apigen.AccessError
		want := tc.at.Path()
		if !errors.As(tc.err, &none) || none.Kind != deployment || len(none.Paths) != 1 || !slices.EqualFunc(none.Paths[0].Steps, want.Steps, func(a, b apigen.PathStep) bool { return a.Kind == b.Kind && a.N == b.N }) {
			t.Errorf("an entity ref to no deployment in %s = %v, want no access to it at %v", name, tc.err, want)
		}
	}
	if err := ValidateGrantChange(ofRule, nil); err != nil {
		t.Errorf("the delete of a grant = %v", err)
	}

	held.Grants = map[uint64]*apigen.AuthzGrant{8: boundGrant(3, spacesBinding(1, 4), kindsBinding(2, deployment))}
	narrowed := refusalTemplate()
	narrowed.Spec.Arguments = narrowed.Spec.Arguments[:1]
	err = held.ValidateTemplateUse(narrowed)
	var law *apigen.LawError
	if !errors.As(err, &law) || law.Law != apigen.LawAuthzTemplateGrantEveryBindingDeclared || len(law.Paths) != 0 || !errors.Is(err, ErrInvalid) {
		t.Errorf("a template that a grant no longer fits = %v, want the law of the bindings with no place", err)
	}
}
