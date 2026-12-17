package migrate

import (
	"errors"
	"slices"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
)

func permissions[T ~uint32, F ~int32](p []F) []T {
	out := make([]T, len(p))
	for i, v := range p {
		out[i] = T(v)
	}
	return out
}

func secretPermissions(p []old.AuthzSecretPermission) []dm.AuthzSecretPermission {
	out := permissions[dm.AuthzSecretPermission](p)
	for i, v := range p {
		switch v {
		case 4:
			out[i] = dm.AuthzSecretPermissionWrite
		case 6:
			out[i] = dm.AuthzSecretPermissionDelete
		}
	}
	return out
}

func spaces(s old.AuthzSpaceScope) dm.AuthzSecretRuleSpaces {
	if s.AllSpaces {
		return dm.AuthzSecretRuleSpaces{AuthzAllSpaces: &dm.AuthzAllSpaces{}}
	}
	return dm.AuthzSecretRuleSpaces{AuthzSpaceValues: &dm.AuthzSpaceValues{Values: s.ExactSpaces.Value.Values}}
}

func templateSpaces(s old.AuthzTemplateSpaceScope) dm.AuthzSecretTemplateRuleSpaces {
	if a := s.Value.Argument; a != nil {
		return dm.AuthzSecretTemplateRuleSpaces{AuthzArgument: authzArgument(a)}
	}
	v := spaces(*s.Value.Spaces)
	return dm.AuthzSecretTemplateRuleSpaces{AuthzSpaceValues: v.AuthzSpaceValues, AuthzAllSpaces: v.AuthzAllSpaces}
}

func effect(e old.AuthzEffect) dm.AuthzRuleEffect {
	return dm.AuthzRuleEffect{AuthzAllow: authzAllow(e.Value.Allow), AuthzDeny: authzDeny(e.Value.Deny)}
}

func rule(r old.AuthzRule) dm.AuthzRule {
	x := dm.AuthzRule{Effect: dm.AuthzRuleEffect(effect(r.Effect))}
	k := r.Kind.Value
	switch {
	case k.Deployment != nil:
		d := k.Deployment
		s := d.Scope.Value
		scope := dm.AuthzDeploymentRuleScope{AuthzDeploymentValues: authzDeploymentValues(s.Deployments)}
		if s.Spaces != nil {
			v := spaces(*s.Spaces)
			scope.AuthzSpaceValues = v.AuthzSpaceValues
			scope.AuthzAllSpaces = v.AuthzAllSpaces
		}
		p := permissions[dm.AuthzDeploymentPermission](d.Permissions)

		x.Kind.AuthzDeploymentRule = &dm.AuthzDeploymentRule{Permissions: p, Scope: scope}
	case k.Secret != nil:
		x.Kind.AuthzSecretRule = &dm.AuthzSecretRule{Permissions: secretPermissions(k.Secret.Permissions), Spaces: dm.AuthzSecretRuleSpaces(spaces(k.Secret.Spaces))}
	case k.PlainValue != nil:
		x.Kind.AuthzPlainValueRule = &dm.AuthzPlainValueRule{
			Permissions: permissions[dm.AuthzPlainValuePermission](k.PlainValue.Permissions),
			Spaces:      dm.AuthzPlainValueRuleSpaces(spaces(k.PlainValue.Spaces)),
		}
	case k.Asset != nil:
		x.Kind.AuthzAssetRule = &dm.AuthzAssetRule{
			Permissions: permissions[dm.AuthzAssetPermission](k.Asset.Permissions),
			Spaces:      dm.AuthzAssetRuleSpaces(spaces(k.Asset.Spaces)),
		}
	case k.ServiceAccount != nil:
		a := k.ServiceAccount
		scope := dm.AuthzServiceAccountRuleServiceAccounts{}
		if !a.ServiceAccounts.Present {
			scope.AuthzAllServiceAccounts = &dm.AuthzAllServiceAccounts{}
		} else {
			scope.AuthzServiceAccountValues = &dm.AuthzServiceAccountValues{Values: a.ServiceAccounts.Value.Values}
		}
		x.Kind.AuthzServiceAccountRule = &dm.AuthzServiceAccountRule{
			Permissions:     permissions[dm.AuthzServiceAccountPermission](a.Permissions),
			ServiceAccounts: scope,
		}
	case k.NetworkPolicy != nil:
		x.Kind.AuthzNetworkPolicyRule = &dm.AuthzNetworkPolicyRule{Permissions: permissions[dm.AuthzNetworkPolicyPermission](k.NetworkPolicy.Permissions)}
	case k.Node != nil:
		x.Kind.AuthzNodeRule = &dm.AuthzNodeRule{Permissions: permissions[dm.AuthzNodePermission](k.Node.Permissions)}
	case k.Space != nil:
		x.Kind.AuthzSpaceRule = &dm.AuthzSpaceRule{Permissions: permissions[dm.AuthzSpacePermission](k.Space.Permissions)}
	case k.NodeAccessPolicy != nil:
		x.Kind.AuthzNodeAccessPolicyRule = &dm.AuthzNodeAccessPolicyRule{Permissions: permissions[dm.AuthzNodeAccessPolicyPermission](k.NodeAccessPolicy.Permissions)}
	case k.SpaceDomainPolicy != nil:
		x.Kind.AuthzSpaceDomainPolicyRule = &dm.AuthzSpaceDomainPolicyRule{Permissions: permissions[dm.AuthzSpaceDomainPolicyPermission](k.SpaceDomainPolicy.Permissions)}
	case k.Cluster != nil:
		x.Kind.AuthzClusterRule = &dm.AuthzClusterRule{Permissions: permissions[dm.AuthzClusterPermission](k.Cluster.Permissions)}
	case k.User != nil:
		x.Kind.AuthzUserRule = &dm.AuthzUserRule{Permissions: permissions[dm.AuthzUserPermission](k.User.Permissions)}
	case k.Access != nil:
		x.Kind.AuthzAccessRule = &dm.AuthzAccessRule{Permissions: permissions[dm.AuthzAccessPermission](k.Access.Permissions)}
	}
	return x
}

func templateRule(r old.AuthzTemplateRule, admin bool) dm.AuthzTemplateRule {
	x := dm.AuthzTemplateRule{Effect: dm.AuthzTemplateRuleEffect(effect(r.Effect))}
	k := r.Kind.Value
	switch {
	case k.Deployment != nil:
		d := k.Deployment
		s := d.Scope.Value
		scope := dm.AuthzDeploymentTemplateRuleScope{AuthzDeploymentValues: authzDeploymentValues(s.Deployments), AuthzArgument: authzArgument(s.Argument)}
		if s.Spaces != nil {
			v := spaces(*s.Spaces)
			scope.AuthzSpaceValues = v.AuthzSpaceValues
			scope.AuthzAllSpaces = v.AuthzAllSpaces
		}
		p := permissions[dm.AuthzDeploymentPermission](d.Permissions)
		if admin && r.Effect.Value.Allow != nil && !r.Effect.Value.Allow.DelegationAllowed {
			p = append(p, dm.AuthzDeploymentPermissionManageIngress)
		}
		x.Kind.AuthzDeploymentTemplateRule = &dm.AuthzDeploymentTemplateRule{Permissions: p, Scope: scope}
	case k.Secret != nil:
		x.Kind.AuthzSecretTemplateRule = &dm.AuthzSecretTemplateRule{
			Permissions: secretPermissions(k.Secret.Permissions),
			Spaces:      dm.AuthzSecretTemplateRuleSpaces(templateSpaces(k.Secret.Spaces)),
		}
	case k.PlainValue != nil:
		x.Kind.AuthzPlainValueTemplateRule = &dm.AuthzPlainValueTemplateRule{
			Permissions: permissions[dm.AuthzPlainValuePermission](k.PlainValue.Permissions),
			Spaces:      dm.AuthzPlainValueTemplateRuleSpaces(templateSpaces(k.PlainValue.Spaces)),
		}
	case k.Asset != nil:
		x.Kind.AuthzAssetTemplateRule = &dm.AuthzAssetTemplateRule{
			Permissions: permissions[dm.AuthzAssetPermission](k.Asset.Permissions),
			Spaces:      dm.AuthzAssetTemplateRuleSpaces(templateSpaces(k.Asset.Spaces)),
		}
	case k.ServiceAccount != nil:
		a := k.ServiceAccount
		scope := dm.AuthzServiceAccountTemplateRuleServiceAccounts{}
		if !a.ServiceAccounts.Present {
			scope.AuthzAllServiceAccounts = &dm.AuthzAllServiceAccounts{}
		} else {
			v := a.ServiceAccounts.Value.Value
			scope.AuthzArgument = authzArgument(v.Argument)
			scope.AuthzServiceAccountValues = authzServiceAccountValues(v.ServiceAccounts)
		}
		x.Kind.AuthzServiceAccountTemplateRule = &dm.AuthzServiceAccountTemplateRule{
			Permissions:     permissions[dm.AuthzServiceAccountPermission](a.Permissions),
			ServiceAccounts: scope,
		}
	case k.NetworkPolicy != nil:
		x.Kind.AuthzNetworkPolicyRule = &dm.AuthzNetworkPolicyRule{Permissions: permissions[dm.AuthzNetworkPolicyPermission](k.NetworkPolicy.Permissions)}
	case k.Node != nil:
		x.Kind.AuthzNodeRule = &dm.AuthzNodeRule{Permissions: permissions[dm.AuthzNodePermission](k.Node.Permissions)}
	case k.Space != nil:
		x.Kind.AuthzSpaceRule = &dm.AuthzSpaceRule{Permissions: permissions[dm.AuthzSpacePermission](k.Space.Permissions)}
	case k.NodeAccessPolicy != nil:
		x.Kind.AuthzNodeAccessPolicyRule = &dm.AuthzNodeAccessPolicyRule{Permissions: permissions[dm.AuthzNodeAccessPolicyPermission](k.NodeAccessPolicy.Permissions)}
	case k.SpaceDomainPolicy != nil:
		x.Kind.AuthzSpaceDomainPolicyRule = &dm.AuthzSpaceDomainPolicyRule{Permissions: permissions[dm.AuthzSpaceDomainPolicyPermission](k.SpaceDomainPolicy.Permissions)}
	case k.Cluster != nil:
		x.Kind.AuthzClusterRule = &dm.AuthzClusterRule{Permissions: permissions[dm.AuthzClusterPermission](k.Cluster.Permissions)}
	case k.User != nil:
		x.Kind.AuthzUserRule = &dm.AuthzUserRule{Permissions: permissions[dm.AuthzUserPermission](k.User.Permissions)}
	case k.Access != nil:
		x.Kind.AuthzAccessRule = &dm.AuthzAccessRule{Permissions: permissions[dm.AuthzAccessPermission](k.Access.Permissions)}
	}
	return x
}

func grantSource(s old.AuthzGrantSource) (dm.AuthzGrantGrant, error) {
	var out dm.AuthzGrantGrant
	if t := s.Value.Template; t != nil {
		g := &dm.AuthzTemplateGrant{TemplateID: t.TemplateID}
		for _, arg := range t.Args {
			v := arg.Values.Value
			g.Args = append(g.Args, dm.AuthzArgumentBinding{
				ArgumentID: arg.ArgumentID,
				Values: dm.AuthzArgumentBindingValues{
					AuthzSpaceValues:          authzSpaceValues(v.Spaces),
					AuthzDeploymentValues:     authzDeploymentValues(v.Deployments),
					AuthzServiceAccountValues: authzServiceAccountValues(v.ServiceAccounts),
				},
			})
		}
		out.AuthzTemplateGrant = g
	} else if rs := s.Value.Rules; rs != nil {
		out.AuthzRules = &dm.AuthzRules{}
		for _, r := range rs.Rules {
			out.AuthzRules.Rules = append(out.AuthzRules.Rules, rule(r))
		}
	} else {
		return out, errors.New("missing grant source")
	}
	return out, nil
}

func peer(p old.NetworkPolicyPeer) dm.NetworkPolicyPeer {
	v := p.Target.Value
	return dm.NetworkPolicyPeer{Target: dm.NetworkPolicyPeerTarget{SpacePeer: spacePeer(v.Space), DeploymentPeer: deploymentPeer(v.Deployment)}}
}

func (c *converter) policySpaces(s old.AuthzSpaceSelector) (dm.NodeAccessSelectorSpaces, error) {
	if len(s.AllSpacesExcluding.Value.Values) > 0 {
		ids := slices.DeleteFunc(slices.Clone(c.spaces), func(id uint64) bool { return slices.Contains(s.AllSpacesExcluding.Value.Values, id) })
		if len(ids) == 0 || len(ids) > 256 {
			return dm.NodeAccessSelectorSpaces{}, errors.New("space exclusions cannot be represented")
		}
		c.ExpandedPolicies++
		return dm.NodeAccessSelectorSpaces{AuthzSpaceValues: &dm.AuthzSpaceValues{Values: ids}}, nil
	}
	return dm.NodeAccessSelectorSpaces(spaces(old.AuthzSpaceScope{ExactSpaces: s.ExactSpaces, AllSpaces: s.AllSpacesExcluding.Present})), nil
}

func (c *converter) access(v *old.CoreEntityValueOneof) (dm.Entity, error) {
	if t := v.AuthzGrantTemplate; t != nil {
		x := &dm.AuthzGrantTemplate{ID: t.ID, Name: t.Name, Builtin: t.Builtin}
		for _, a := range t.Spec.Arguments {
			x.Spec.Arguments = append(x.Spec.Arguments, dm.AuthzTemplateArgument{ID: a.ID, Name: a.Name, Kind: dm.AuthzArgumentKind(a.Kind)})
		}
		admin := t.Builtin && (t.Name == "cluster_admin" || t.Name == "space_admin")
		for _, r := range t.Spec.Rules {
			x.Spec.Rules = append(x.Spec.Rules, templateRule(r, admin))
		}
		return x, nil
	}
	if g := v.AuthzGrant; g != nil {
		source, err := grantSource(g.Grant)
		if err != nil {
			return nil, err
		}
		x := &dm.AuthzGrant{
			ID:       g.ID,
			Name:     optional(g.Name),
			Disabled: g.Disabled,
			Builtin:  dm.AuthzGrantBuiltin(g.Builtin + 1),
			Grant:    source,
		}
		u := g.Users
		if u.ExactUsers.Present {
			x.Users.AuthzExactUsers = &dm.AuthzExactUsers{Users: u.ExactUsers.Value.Values}
		}
		if u.ExactServiceAccounts.Present {
			x.Users.AuthzExactServiceAccounts = &dm.AuthzExactServiceAccounts{ServiceAccounts: u.ExactServiceAccounts.Value.Values}
		}
		if u.AllUsersExcluding.Present {
			x.Users.AuthzAllUsers = &dm.AuthzAllUsers{Excluding: u.AllUsersExcluding.Value.Values}
		}
		return x, nil
	}
	if p := v.NetworkPolicy; p != nil {
		x := &dm.NetworkPolicy{ID: p.ID, Action: dm.NetworkPolicyAction(p.Action), Source: peer(p.Source), Destination: peer(p.Destination)}
		for _, port := range p.Ports {
			x.Ports = append(x.Ports, dm.NetPortMatch{Protocol: dm.NetProtocol(port.Protocol), Range: dm.PortRange{Start: port.Range.Start, End: port.Range.End}})
		}
		return x, nil
	}
	if p := v.NodeAccessPolicy; p != nil {
		x := &dm.NodeAccessPolicy{ID: p.ID, Name: p.Name, Disabled: p.Disabled, Builtin: dm.NodeAccessBuiltinNone}
		if p.Builtin == 2 {
			x.Builtin = dm.NodeAccessBuiltinDefault
		}
		if n := p.Nodes; n.ExactNodes.Present {
			x.Nodes.ExactNodes = &dm.ExactNodes{Nodes: n.ExactNodes.Value.Values}
		} else {
			x.Nodes.AllNodes = &dm.AllNodes{Excluding: n.AllNodesExcluding.Value.Values}
		}
		x.Rule.Effect = dm.NodeAccessEffectDeny
		if p.Rule.Effect.Value.Allow != nil {
			x.Rule.Effect = dm.NodeAccessEffectAllow
		}
		s := p.Rule.Selector
		scope, err := c.policySpaces(s.Spaces)
		if err != nil {
			return nil, err
		}
		x.Rule.Selector.Spaces = scope
		if a := s.Permissions; a.ExactPermissions.Present {
			x.Rule.Selector.Permissions.ExactNodePermissions = &dm.ExactNodePermissions{Permissions: permissions[dm.NodePermission](a.ExactPermissions.Value.Values)}
		} else {
			x.Rule.Selector.Permissions.AllNodePermissions = &dm.AllNodePermissions{Excluding: permissions[dm.NodePermission](a.AllPermissionsExcluding.Value.Values)}
		}
		return x, nil
	}
	if p := v.SpaceDomainPolicy; p != nil {
		x := &dm.SpaceDomainPolicy{ID: p.ID, Name: p.Name, Disabled: p.Disabled}
		x.Rule.Effect = dm.SpaceDomainEffectDeny
		if p.Rule.Effect.Value.Allow != nil {
			x.Rule.Effect = dm.SpaceDomainEffectAllow
		}
		s := p.Rule.Selector
		scope, err := c.policySpaces(s.Spaces)
		if err != nil {
			return nil, err
		}
		x.Rule.Selector.Spaces = dm.SpaceDomainSelectorSpaces(scope)
		if a := s.Domains; a.ExactDomains.Present {
			x.Rule.Selector.Domains.ExactDomains = &dm.ExactDomains{Domains: a.ExactDomains.Value.Values}
		} else {
			x.Rule.Selector.Domains.AllDomains = &dm.AllDomains{Excluding: a.AllDomainsExcluding.Value.Values}
		}
		return x, nil
	}
	return nil, errors.New("unsupported entity")
}

func authzAllow(v *old.AuthzAllow) *dm.AuthzAllow {
	if v == nil {
		return nil
	}
	return &dm.AuthzAllow{DelegationAllowed: v.DelegationAllowed}
}

func authzArgument(v *old.AuthzArgument) *dm.AuthzArgument {
	if v == nil {
		return nil
	}
	return &dm.AuthzArgument{ArgumentID: v.ArgumentID}
}

func authzDeny(v *old.AuthzDeny) *dm.AuthzDeny {
	if v == nil {
		return nil
	}
	return &dm.AuthzDeny{DelegatedOnly: v.DelegatedOnly}
}

func authzDeploymentValues(v *old.AuthzDeploymentValues) *dm.AuthzDeploymentValues {
	if v == nil {
		return nil
	}
	return &dm.AuthzDeploymentValues{Values: v.Values}
}

func authzServiceAccountValues(v *old.AuthzServiceAccountValues) *dm.AuthzServiceAccountValues {
	if v == nil {
		return nil
	}
	return &dm.AuthzServiceAccountValues{Values: v.Values}
}

func authzSpaceValues(v *old.AuthzSpaceValues) *dm.AuthzSpaceValues {
	if v == nil {
		return nil
	}
	return &dm.AuthzSpaceValues{Values: v.Values}
}

func deploymentPeer(v *old.DeploymentPeer) *dm.DeploymentPeer {
	if v == nil {
		return nil
	}
	return &dm.DeploymentPeer{DeploymentID: v.DeploymentID}
}

func spacePeer(v *old.SpacePeer) *dm.SpacePeer {
	if v == nil {
		return nil
	}
	return &dm.SpacePeer{SpaceID: v.SpaceID}
}
