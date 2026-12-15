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
		Grant:   Direct(DefaultUserVisibilityRule()),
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

func Direct(rules ...apigen.AuthzRule) apigen.AuthzGrantSource {
	return apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rules: &apigen.AuthzRules{Rules: rules}}}
}

func DefaultUserVisibilityRule() apigen.AuthzRule {
	var r apigen.AuthzRule
	r.Effect = Allow(true)
	r.Kind.Value.User = &apigen.AuthzUserRule{Permissions: []apigen.AuthzUserPermission{apigen.AuthzUserPermission_AUTHZ_USER_PERMISSION_VIEW}}
	return r
}

func BuiltinTemplates() []*apigen.AuthzGrantTemplate {
	cluster := &apigen.AuthzGrantTemplate{ID: ClusterAdminTemplateID, Name: "cluster_admin", Builtin: true}
	space := &apigen.AuthzGrantTemplate{ID: SpaceAdminTemplateID, Name: "space_admin", Builtin: true}
	space.Spec.Arguments = []apigen.AuthzTemplateArgument{{ID: spaceAdminSpacesArgID, Name: "spaces", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE}}
	all := &apigen.AuthzSpaceScope{AllSpaces: true}
	argument := &apigen.AuthzArgument{ArgumentID: spaceAdminSpacesArgID}
	for _, t := range []*apigen.AuthzGrantTemplate{cluster, space} {
		var spaces apigen.AuthzTemplateSpaceScope
		var scope apigen.AuthzTemplateDeploymentScope
		if t == cluster {
			spaces.Value.Spaces = all
			scope.Value.Spaces = all
		} else {
			spaces.Value.Argument = argument
			scope.Value.Argument = argument
		}
		add := func(delegated bool, k apigen.AuthzTemplateRuleKindValueOneof) {
			t.Spec.Rules = append(t.Spec.Rules, apigen.AuthzTemplateRule{Effect: Allow(delegated), Kind: apigen.AuthzTemplateRuleKind{Value: k}})
		}
		deployment := []apigen.AuthzDeploymentPermission{
			apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_VIEW,
			apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_VIEW_LOGS,
			apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_WRITE,
			apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_DELETE,
		}
		if t == cluster {
			deployment = append(deployment,
				apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_HOST_MOUNTS,
				apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_HOST_NETWORK,
				apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_PRIVILEGED_PORTS,
			)
		}
		add(false, apigen.AuthzTemplateRuleKindValueOneof{Deployment: &apigen.AuthzDeploymentTemplateRule{Permissions: deployment, Scope: scope}})
		add(false, apigen.AuthzTemplateRuleKindValueOneof{Secret: &apigen.AuthzSecretTemplateRule{Permissions: []apigen.AuthzSecretPermission{
			apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_VIEW,
			apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_REVEAL,
			apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_WRITE,
			apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_DELETE,
		}, Spaces: spaces}})
		add(false, apigen.AuthzTemplateRuleKindValueOneof{PlainValue: &apigen.AuthzPlainValueTemplateRule{Permissions: []apigen.AuthzPlainValuePermission{
			apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_VIEW,
			apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_WRITE,
			apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_DELETE,
		}, Spaces: spaces}})
		add(false, apigen.AuthzTemplateRuleKindValueOneof{Asset: &apigen.AuthzAssetTemplateRule{Permissions: []apigen.AuthzAssetPermission{
			apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_VIEW,
			apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_WRITE,
			apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_DELETE,
		}, Spaces: spaces}})
		if t == cluster {
			add(false, apigen.AuthzTemplateRuleKindValueOneof{ServiceAccount: &apigen.AuthzServiceAccountTemplateRule{Permissions: []apigen.AuthzServiceAccountPermission{
				apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_VIEW,
				apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_MANAGE,
				apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_RUN_AS,
			}}})
			add(false, apigen.AuthzTemplateRuleKindValueOneof{NetworkPolicy: &apigen.AuthzNetworkPolicyRule{Permissions: []apigen.AuthzNetworkPolicyPermission{
				apigen.AuthzNetworkPolicyPermission_AUTHZ_NETWORK_POLICY_PERMISSION_VIEW,
				apigen.AuthzNetworkPolicyPermission_AUTHZ_NETWORK_POLICY_PERMISSION_MANAGE,
			}}})
			add(false, apigen.AuthzTemplateRuleKindValueOneof{Node: &apigen.AuthzNodeRule{Permissions: []apigen.AuthzNodePermission{
				apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_VIEW,
				apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_VIEW_LOGS,
				apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_ENROL,
				apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_UPDATE,
				apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_EVICT,
				apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_UPGRADE,
			}}})
			add(false, apigen.AuthzTemplateRuleKindValueOneof{Space: &apigen.AuthzSpaceRule{Permissions: []apigen.AuthzSpacePermission{
				apigen.AuthzSpacePermission_AUTHZ_SPACE_PERMISSION_MANAGE,
			}}})
			add(false, apigen.AuthzTemplateRuleKindValueOneof{NodeAccessPolicy: &apigen.AuthzNodeAccessPolicyRule{Permissions: []apigen.AuthzNodeAccessPolicyPermission{
				apigen.AuthzNodeAccessPolicyPermission_AUTHZ_NODE_ACCESS_POLICY_PERMISSION_VIEW,
				apigen.AuthzNodeAccessPolicyPermission_AUTHZ_NODE_ACCESS_POLICY_PERMISSION_MANAGE,
			}}})
			add(false, apigen.AuthzTemplateRuleKindValueOneof{SpaceDomainPolicy: &apigen.AuthzSpaceDomainPolicyRule{Permissions: []apigen.AuthzSpaceDomainPolicyPermission{
				apigen.AuthzSpaceDomainPolicyPermission_AUTHZ_SPACE_DOMAIN_POLICY_PERMISSION_VIEW,
				apigen.AuthzSpaceDomainPolicyPermission_AUTHZ_SPACE_DOMAIN_POLICY_PERMISSION_MANAGE,
			}}})
			add(false, apigen.AuthzTemplateRuleKindValueOneof{Cluster: &apigen.AuthzClusterRule{Permissions: []apigen.AuthzClusterPermission{
				apigen.AuthzClusterPermission_AUTHZ_CLUSTER_PERMISSION_VIEW,
				apigen.AuthzClusterPermission_AUTHZ_CLUSTER_PERMISSION_CONFIGURE,
			}}})
			add(false, apigen.AuthzTemplateRuleKindValueOneof{User: &apigen.AuthzUserRule{Permissions: []apigen.AuthzUserPermission{
				apigen.AuthzUserPermission_AUTHZ_USER_PERMISSION_VIEW,
			}}})
			add(false, apigen.AuthzTemplateRuleKindValueOneof{Access: &apigen.AuthzAccessRule{Permissions: []apigen.AuthzAccessPermission{
				apigen.AuthzAccessPermission_AUTHZ_ACCESS_PERMISSION_VIEW,
				apigen.AuthzAccessPermission_AUTHZ_ACCESS_PERMISSION_WRITE,
			}}})
		}
		add(true, apigen.AuthzTemplateRuleKindValueOneof{Deployment: &apigen.AuthzDeploymentTemplateRule{Permissions: []apigen.AuthzDeploymentPermission{
			apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_VIEW,
			apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_WRITE,
			apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_DELETE,
		}, Scope: scope}})
		add(true, apigen.AuthzTemplateRuleKindValueOneof{Secret: &apigen.AuthzSecretTemplateRule{Permissions: []apigen.AuthzSecretPermission{
			apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_VIEW,
			apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_WRITE,
		}, Spaces: spaces}})
		add(true, apigen.AuthzTemplateRuleKindValueOneof{PlainValue: &apigen.AuthzPlainValueTemplateRule{Permissions: []apigen.AuthzPlainValuePermission{
			apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_VIEW,
			apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_WRITE,
			apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_DELETE,
		}, Spaces: spaces}})
		add(true, apigen.AuthzTemplateRuleKindValueOneof{Asset: &apigen.AuthzAssetTemplateRule{Permissions: []apigen.AuthzAssetPermission{
			apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_VIEW,
			apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_WRITE,
			apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_DELETE,
		}, Spaces: spaces}})
	}
	return []*apigen.AuthzGrantTemplate{cluster, space}
}
