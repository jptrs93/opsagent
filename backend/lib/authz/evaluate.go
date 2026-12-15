package authz

import (
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// A grant is expanded once per access generation. A scoped permission
// covers a set of spaces or exact entities, never both.
type permission struct {
	kind      apigen.AuthzEntityKind
	verb      apigen.AuthzVerb
	deny      bool
	delegated bool
	spaces    *apigen.AuthzSpaceScope
	ids       []uint64
}

type binding map[uint32]apigen.AuthzArgumentValuesValueOneof

func (b binding) spaces(a *apigen.AuthzArgument, fixed *apigen.AuthzSpaceScope) *apigen.AuthzSpaceScope {
	if a == nil {
		return fixed
	}
	return &apigen.AuthzSpaceScope{ExactSpaces: apigen.Some(apigen.SpaceIdList{Values: b[a.ArgumentID].Spaces.Values})}
}

func expand(g *apigen.AuthzGrant, templates map[uint64]*apigen.AuthzGrantTemplate) []permission {
	var out []permission
	add := func(effect apigen.AuthzEffect, kind apigen.AuthzEntityKind, verb apigen.AuthzVerb, spaces *apigen.AuthzSpaceScope, ids []uint64) {
		p := permission{kind: kind, verb: verb, spaces: spaces, ids: ids}
		if d := effect.Value.Deny; d != nil {
			p.deny = true
			p.delegated = d.DelegatedOnly
		} else {
			p.delegated = effect.Value.Allow.DelegationAllowed
		}
		out = append(out, p)
	}
	if direct := g.Grant.Value.Rules; direct != nil {
		for _, rule := range direct.Rules {
			k := rule.Kind.Value
			switch {
			case k.Deployment != nil:
				scope := k.Deployment.Scope.Value
				var ids []uint64
				spaces := scope.Spaces
				if scope.Deployments != nil {
					ids = scope.Deployments.Values
				}
				for _, v := range k.Deployment.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, deploymentVerbs[v], spaces, ids)
				}
			case k.Secret != nil:
				for _, v := range k.Secret.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, secretVerbs[v], &k.Secret.Spaces, nil)
				}
			case k.PlainValue != nil:
				for _, v := range k.PlainValue.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE, plainValueVerbs[v], &k.PlainValue.Spaces, nil)
				}
			case k.Asset != nil:
				for _, v := range k.Asset.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET, assetVerbs[v], &k.Asset.Spaces, nil)
				}
			case k.NetworkPolicy != nil:
				for _, v := range k.NetworkPolicy.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NETWORK_POLICY, networkPolicyVerbs[v], nil, nil)
				}
			case k.ServiceAccount != nil:
				for _, v := range k.ServiceAccount.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT, serviceAccountVerbs[v], nil, k.ServiceAccount.ServiceAccounts.Value.Values)
				}
			case k.Node != nil:
				for _, v := range k.Node.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE, nodeVerbs[v], nil, nil)
				}
			case k.Space != nil:
				for _, v := range k.Space.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE, spaceVerbs[v], nil, nil)
				}
			case k.NodeAccessPolicy != nil:
				for _, v := range k.NodeAccessPolicy.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE_ACCESS_POLICY, nodeAccessPolicyVerbs[v], nil, nil)
				}
			case k.SpaceDomainPolicy != nil:
				for _, v := range k.SpaceDomainPolicy.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE_DOMAIN_POLICY, spaceDomainPolicyVerbs[v], nil, nil)
				}
			case k.Cluster != nil:
				for _, v := range k.Cluster.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER, clusterVerbs[v], nil, nil)
				}
			case k.User != nil:
				for _, v := range k.User.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER, userVerbs[v], nil, nil)
				}
			case k.Access != nil:
				for _, v := range k.Access.Permissions {
					add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS, accessVerbs[v], nil, nil)
				}
			}
		}
		return out
	}
	tg := g.Grant.Value.Template
	b := binding{}
	for _, arg := range tg.Args {
		b[arg.ArgumentID] = arg.Values.Value
	}
	for _, rule := range templates[tg.TemplateID].Spec.Rules {
		k := rule.Kind.Value
		switch {
		case k.Deployment != nil:
			scope := k.Deployment.Scope.Value
			var ids []uint64
			spaces := scope.Spaces
			if scope.Deployments != nil {
				ids = scope.Deployments.Values
			}
			if a := scope.Argument; a != nil {
				v := b[a.ArgumentID]
				if v.Deployments != nil {
					ids = v.Deployments.Values
				} else {
					spaces = b.spaces(a, nil)
				}
			}
			for _, v := range k.Deployment.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, deploymentVerbs[v], spaces, ids)
			}
		case k.Secret != nil:
			f := k.Secret.Spaces.Value
			spaces := b.spaces(f.Argument, f.Spaces)
			for _, v := range k.Secret.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, secretVerbs[v], spaces, nil)
			}
		case k.PlainValue != nil:
			f := k.PlainValue.Spaces.Value
			spaces := b.spaces(f.Argument, f.Spaces)
			for _, v := range k.PlainValue.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE, plainValueVerbs[v], spaces, nil)
			}
		case k.Asset != nil:
			f := k.Asset.Spaces.Value
			spaces := b.spaces(f.Argument, f.Spaces)
			for _, v := range k.Asset.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET, assetVerbs[v], spaces, nil)
			}
		case k.NetworkPolicy != nil:
			for _, v := range k.NetworkPolicy.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NETWORK_POLICY, networkPolicyVerbs[v], nil, nil)
			}
		case k.ServiceAccount != nil:
			var ids []uint64
			if k.ServiceAccount.ServiceAccounts.Present {
				f := k.ServiceAccount.ServiceAccounts.Value.Value
				if f.Argument != nil {
					ids = b[f.Argument.ArgumentID].ServiceAccounts.Values
				} else {
					ids = f.ServiceAccounts.Values
				}
			}
			for _, v := range k.ServiceAccount.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT, serviceAccountVerbs[v], nil, ids)
			}
		case k.Node != nil:
			for _, v := range k.Node.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE, nodeVerbs[v], nil, nil)
			}
		case k.Space != nil:
			for _, v := range k.Space.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE, spaceVerbs[v], nil, nil)
			}
		case k.NodeAccessPolicy != nil:
			for _, v := range k.NodeAccessPolicy.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE_ACCESS_POLICY, nodeAccessPolicyVerbs[v], nil, nil)
			}
		case k.SpaceDomainPolicy != nil:
			for _, v := range k.SpaceDomainPolicy.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE_DOMAIN_POLICY, spaceDomainPolicyVerbs[v], nil, nil)
			}
		case k.Cluster != nil:
			for _, v := range k.Cluster.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER, clusterVerbs[v], nil, nil)
			}
		case k.User != nil:
			for _, v := range k.User.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER, userVerbs[v], nil, nil)
			}
		case k.Access != nil:
			for _, v := range k.Access.Permissions {
				add(rule.Effect, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS, accessVerbs[v], nil, nil)
			}
		}
	}
	return out
}

var deploymentVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_VIEW:                 apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_VIEW_LOGS:            apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS,
	apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_WRITE:                apigen.AuthzVerb_AUTHZ_VERB_WRITE,
	apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_DELETE:               apigen.AuthzVerb_AUTHZ_VERB_DELETE,
	apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_HOST_MOUNTS:      apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS,
	apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_HOST_NETWORK:     apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK,
	apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_PRIVILEGED_PORTS: apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS,
}
var secretVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_VIEW:   apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_REVEAL: apigen.AuthzVerb_AUTHZ_VERB_REVEAL,
	apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_WRITE:  apigen.AuthzVerb_AUTHZ_VERB_WRITE,
	apigen.AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_DELETE: apigen.AuthzVerb_AUTHZ_VERB_DELETE,
}
var plainValueVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_VIEW:   apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_WRITE:  apigen.AuthzVerb_AUTHZ_VERB_WRITE,
	apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_DELETE: apigen.AuthzVerb_AUTHZ_VERB_DELETE,
}
var assetVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_VIEW:   apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_WRITE:  apigen.AuthzVerb_AUTHZ_VERB_WRITE,
	apigen.AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_DELETE: apigen.AuthzVerb_AUTHZ_VERB_DELETE,
}
var networkPolicyVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzNetworkPolicyPermission_AUTHZ_NETWORK_POLICY_PERMISSION_VIEW:   apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzNetworkPolicyPermission_AUTHZ_NETWORK_POLICY_PERMISSION_MANAGE: apigen.AuthzVerb_AUTHZ_VERB_MANAGE,
}
var serviceAccountVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_VIEW:   apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_MANAGE: apigen.AuthzVerb_AUTHZ_VERB_MANAGE,
	apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_RUN_AS: apigen.AuthzVerb_AUTHZ_VERB_RUN_AS,
}
var nodeVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_VIEW:      apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_VIEW_LOGS: apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS,
	apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_ENROL:     apigen.AuthzVerb_AUTHZ_VERB_ENROL,
	apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_UPDATE:    apigen.AuthzVerb_AUTHZ_VERB_UPDATE,
	apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_EVICT:     apigen.AuthzVerb_AUTHZ_VERB_EVICT,
	apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_UPGRADE:   apigen.AuthzVerb_AUTHZ_VERB_UPGRADE,
}
var spaceVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzSpacePermission_AUTHZ_SPACE_PERMISSION_MANAGE: apigen.AuthzVerb_AUTHZ_VERB_MANAGE,
}
var nodeAccessPolicyVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzNodeAccessPolicyPermission_AUTHZ_NODE_ACCESS_POLICY_PERMISSION_VIEW:   apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzNodeAccessPolicyPermission_AUTHZ_NODE_ACCESS_POLICY_PERMISSION_MANAGE: apigen.AuthzVerb_AUTHZ_VERB_MANAGE,
}
var spaceDomainPolicyVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzSpaceDomainPolicyPermission_AUTHZ_SPACE_DOMAIN_POLICY_PERMISSION_VIEW:   apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzSpaceDomainPolicyPermission_AUTHZ_SPACE_DOMAIN_POLICY_PERMISSION_MANAGE: apigen.AuthzVerb_AUTHZ_VERB_MANAGE,
}
var clusterVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzClusterPermission_AUTHZ_CLUSTER_PERMISSION_VIEW:      apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzClusterPermission_AUTHZ_CLUSTER_PERMISSION_CONFIGURE: apigen.AuthzVerb_AUTHZ_VERB_CONFIGURE,
}
var userVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzUserPermission_AUTHZ_USER_PERMISSION_VIEW: apigen.AuthzVerb_AUTHZ_VERB_VIEW,
}
var accessVerbs = [...]apigen.AuthzVerb{
	apigen.AuthzAccessPermission_AUTHZ_ACCESS_PERMISSION_VIEW:  apigen.AuthzVerb_AUTHZ_VERB_VIEW,
	apigen.AuthzAccessPermission_AUTHZ_ACCESS_PERMISSION_WRITE: apigen.AuthzVerb_AUTHZ_VERB_WRITE,
}

// Permission maps a mutation on a resource to the permission the rule lists.
// Operations with more specific permissions ask for those directly.
func Permission(verb apigen.AuthzVerb, kind apigen.AuthzEntityKind) apigen.AuthzVerb {
	switch verb {
	case apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, apigen.AuthzVerb_AUTHZ_VERB_DELETE:
		switch kind {
		case apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NETWORK_POLICY, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE_ACCESS_POLICY, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE_DOMAIN_POLICY:
			return apigen.AuthzVerb_AUTHZ_VERB_MANAGE
		case apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER:
			return apigen.AuthzVerb_AUTHZ_VERB_CONFIGURE
		case apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE:
			if verb == apigen.AuthzVerb_AUTHZ_VERB_CREATE {
				return apigen.AuthzVerb_AUTHZ_VERB_ENROL
			}
			if verb == apigen.AuthzVerb_AUTHZ_VERB_DELETE {
				return apigen.AuthzVerb_AUTHZ_VERB_EVICT
			}
			return verb
		case apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS:
			return apigen.AuthzVerb_AUTHZ_VERB_WRITE
		}
		if verb != apigen.AuthzVerb_AUTHZ_VERB_DELETE {
			return apigen.AuthzVerb_AUTHZ_VERB_WRITE
		}
	}
	return verb
}

func SystemSpaceAllows(req RequestedAccess) bool {
	switch req.EntityType {
	case apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET:
		return req.SpaceID != 0
	case apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT:
		return req.SpaceID == 0
	}
	return true
}

func (p permission) applies(delegated bool) bool {
	if p.deny {
		return delegated || !p.delegated
	}
	return !delegated || p.delegated
}

func (p permission) covers(req RequestedAccess) bool {
	if p.spaces != nil {
		return p.spaces.AllSpaces || slices.Contains(p.spaces.ExactSpaces.Value.Values, req.SpaceID)
	}
	return p.ids == nil || (req.EntityID != 0 && slices.Contains(p.ids, req.EntityID))
}
