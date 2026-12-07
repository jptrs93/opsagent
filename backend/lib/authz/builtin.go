package authz

import (
	"bytes"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const (
	ClusterAdminTemplateID uint64 = 1
	SpaceAdminTemplateID   uint64 = 2
)

const spaceAdminSpacesArgID uint32 = 1

// UserVisibilityGrantName names the builtin grant that makes the user roster
// visible to everyone, so a space-limited operator can resolve names for
// audit display. It is always enabled.
const UserVisibilityGrantName = "default_user_visibility"

func ExactUsers(ids ...uint64) apigen.AuthzUserSelector {
	return apigen.AuthzUserSelector{ExactUsers: apigen.Some(apigen.UserIdList{Values: ids})}
}

func ExactServiceAccounts(ids ...uint64) apigen.AuthzUserSelector {
	return apigen.AuthzUserSelector{ExactServiceAccounts: apigen.Some(apigen.ServiceAccountIdList{Values: ids})}
}

func AllUsersExcluding(ids ...uint64) apigen.AuthzUserSelector {
	return apigen.AuthzUserSelector{AllUsersExcluding: apigen.Some(apigen.UserIdList{Values: ids})}
}

func BuiltinGrants() []apigen.AuthzGrant {
	return []apigen.AuthzGrant{{
		Name:    apigen.Some(UserVisibilityGrantName),
		Builtin: apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY,
		Users:   AllUsersExcluding(),
		Grant:   apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: DefaultUserVisibilityRule()}},
	}}
}

func SameGrantDefinition(a, b *apigen.AuthzGrant) bool {
	x, y := *a, *b
	x.ID, y.ID = 0, 0
	return bytes.Equal(x.Encode(), y.Encode())
}

func Allow(delegationAllowed bool) apigen.AuthzEffect {
	return apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Allow: &apigen.AuthzAllow{DelegationAllowed: delegationAllowed}}}
}

func AllVerbsExcluding(vs ...apigen.AuthzVerb) apigen.AuthzPermissionSelector {
	return apigen.AuthzPermissionSelector{AllVerbsExcluding: apigen.Some(apigen.AuthzVerbList{Values: vs})}
}

func ExactVerbs(vs ...apigen.AuthzVerb) apigen.AuthzPermissionSelector {
	return apigen.AuthzPermissionSelector{ExactVerbs: apigen.Some(apigen.AuthzVerbList{Values: vs})}
}

func AllSpacesExcluding(ids ...uint64) apigen.AuthzSpaceSelector {
	return apigen.AuthzSpaceSelector{AllSpacesExcluding: apigen.Some(apigen.SpaceIdList{Values: ids})}
}

func ExactSpaces(ids ...uint64) apigen.AuthzSpaceSelector {
	return apigen.AuthzSpaceSelector{ExactSpaces: apigen.Some(apigen.SpaceIdList{Values: ids})}
}

func AllEntityTypesExcluding(ks ...apigen.AuthzEntityKind) apigen.AuthzEntityTypeSelector {
	return apigen.AuthzEntityTypeSelector{AllEntityTypesExcluding: apigen.Some(apigen.AuthzEntityKindList{Values: ks})}
}

func ExactEntityTypes(ks ...apigen.AuthzEntityKind) apigen.AuthzEntityTypeSelector {
	return apigen.AuthzEntityTypeSelector{ExactEntityTypes: apigen.Some(apigen.AuthzEntityKindList{Values: ks})}
}

func AllEntityRefs() apigen.AuthzEntityRefSelector {
	return apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{})}
}

func TemplatePermissions(sel apigen.AuthzPermissionSelector) apigen.AuthzTemplatePermissionSelector {
	return apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Selector: &sel}}
}

func TemplateSpaces(sel apigen.AuthzSpaceSelector) apigen.AuthzTemplateSpaceSelector {
	return apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Selector: &sel}}
}

func TemplateSpacesArgument(id uint32) apigen.AuthzTemplateSpaceSelector {
	return apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: id}}}
}

func TemplateEntityTypes(sel apigen.AuthzEntityTypeSelector) apigen.AuthzTemplateEntityTypeSelector {
	return apigen.AuthzTemplateEntityTypeSelector{Value: apigen.AuthzTemplateEntityTypeSelectorValueOneof{Selector: &sel}}
}

func TemplateEntityRefs(sel apigen.AuthzEntityRefSelector) apigen.AuthzTemplateEntityRefSelector {
	return apigen.AuthzTemplateEntityRefSelector{Value: apigen.AuthzTemplateEntityRefSelectorValueOneof{Selector: &sel}}
}

func DefaultUserVisibilityRule() *apigen.AuthzRule {
	return &apigen.AuthzRule{
		Effect: Allow(true),
		Selector: apigen.AuthzSelector{
			Permissions: ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW),
			Spaces:      ExactSpaces(0),
			EntityTypes: ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER),
			EntityRefs:  AllEntityRefs(),
		},
	}
}

func BuiltinTemplates() []*apigen.AuthzGrantTemplate {
	withoutHostAccess := func() apigen.AuthzPermissionSelector {
		return AllVerbsExcluding(
			apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS,
			apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK,
			apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS,
		)
	}
	// delegableRules is what an agent session inherits from the grant. Secrets
	// are split out of the general rule and handed back view+create: an agent
	// can see that a secret exists, mint one, and wire it into a deployment,
	// but cannot read back, change, or destroy a value an operator owns —
	// reveal, edit, and delete stay human-only. Nothing outside these rules
	// narrows a delegated token, so this is the whole of what agents may do.
	// Agent sessions also lose view_logs: deployment logs can echo secret
	// values at runtime, which would sidestep the create-only secret boundary
	// below. Host access also requires an explicit grant for agent sessions.
	agentPerms := func() apigen.AuthzPermissionSelector {
		return AllVerbsExcluding(
			apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS,
			apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK,
			apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS,
			apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS,
		)
	}
	delegableRules := func(spaces func() apigen.AuthzTemplateSpaceSelector) []apigen.AuthzTemplateRule {
		return []apigen.AuthzTemplateRule{
			{
				Effect: Allow(true),
				Selector: apigen.AuthzTemplateSelector{
					Permissions: TemplatePermissions(agentPerms()),
					Spaces:      spaces(),
					EntityTypes: TemplateEntityTypes(AllEntityTypesExcluding(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET)),
					EntityRefs:  TemplateEntityRefs(AllEntityRefs()),
				},
			},
			{
				Effect: Allow(true),
				Selector: apigen.AuthzTemplateSelector{
					Permissions: TemplatePermissions(ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzVerb_AUTHZ_VERB_CREATE)),
					Spaces:      spaces(),
					EntityTypes: TemplateEntityTypes(ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET)),
					EntityRefs:  TemplateEntityRefs(AllEntityRefs()),
				},
			},
		}
	}
	allSpaces := func() apigen.AuthzTemplateSpaceSelector { return TemplateSpaces(AllSpacesExcluding()) }
	// clusterAdminSpaces is every space but 0: cluster-level entities stay
	// human-only even for a fully privileged agent.
	clusterAdminSpaces := func() apigen.AuthzTemplateSpaceSelector { return TemplateSpaces(AllSpacesExcluding(0)) }
	spaceAdminSpaces := func() apigen.AuthzTemplateSpaceSelector { return TemplateSpacesArgument(spaceAdminSpacesArgID) }
	// Human cluster admins have host access everywhere. Space admins and both
	// roles' agent sessions require an additional grant for host access.
	templateRules := func(operatorPermissions apigen.AuthzPermissionSelector, operatorSpaces, delegableSpaces func() apigen.AuthzTemplateSpaceSelector) []apigen.AuthzTemplateRule {
		rules := []apigen.AuthzTemplateRule{{
			Effect: Allow(false),
			Selector: apigen.AuthzTemplateSelector{
				Permissions: TemplatePermissions(operatorPermissions),
				Spaces:      operatorSpaces(),
				EntityTypes: TemplateEntityTypes(AllEntityTypesExcluding()),
				EntityRefs:  TemplateEntityRefs(AllEntityRefs()),
			},
		}}
		return append(rules, delegableRules(delegableSpaces)...)
	}
	return []*apigen.AuthzGrantTemplate{
		{
			ID:      ClusterAdminTemplateID,
			Name:    "cluster_admin",
			Builtin: true,
			Spec:    apigen.AuthzGrantTemplateSpec{Rules: templateRules(AllVerbsExcluding(), allSpaces, clusterAdminSpaces)},
		},
		{
			ID:      SpaceAdminTemplateID,
			Name:    "space_admin",
			Builtin: true,
			Spec: apigen.AuthzGrantTemplateSpec{
				Arguments: []apigen.AuthzTemplateArgument{{ID: spaceAdminSpacesArgID, Name: "spaces", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE}},
				Rules:     templateRules(withoutHostAccess(), spaceAdminSpaces, spaceAdminSpaces),
			},
		},
	}
}
