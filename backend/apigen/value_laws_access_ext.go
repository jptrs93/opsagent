package apigen

import (
	"cmp"
	"slices"
	"strings"
	"unicode/utf8"
)

// The value checks of a grant, a grant template, the three policy types and
// the system config.

func lowerSnake(s string) bool {
	if s == "" || s[0] < 'a' || s[0] > 'z' {
		return false
	}
	for i := 1; i < len(s); i++ {
		if b := s[i]; (b < 'a' || b > 'z') && (b < '0' || b > '9') && b != '_' {
			return false
		}
	}
	return true
}

func lawIdentifier(c *ValueCheck, at At, s string) {
	if utf8.RuneCountInString(s) > 64 {
		c.law(LawIdentifierMaxLength, at)
	}
	if !lowerSnake(s) {
		c.law(LawIdentifierLowerSnake, at)
	}
}

func lawDomainPattern(c *ValueCheck, at At, s string) {
	host := strings.TrimPrefix(s, "*.")
	if utf8.RuneCountInString(host) > 253 || !CanonicalHostname(host) {
		c.law(LawDomainPatternHostnameOrWildcard, at)
	}
}

// selectorLaws is the laws that every selector of two optional lists
// states, by the laws of its owner.
type selectorLaws struct {
	oneOrTheOther, exactNotEmpty Law
}

func checkSelector[T any](c *ValueCheck, at At, laws selectorLaws, exact, excluding Maybe[T], exactLen int) {
	if exact.Present == excluding.Present {
		c.law(laws.oneOrTheOther, at)
	}
	if exact.Present && exactLen == 0 {
		c.law(laws.exactNotEmpty, at.F(1))
	}
}

// checkListForm is the laws of the form of a list of a policy selector: at
// most 256 values, in ascending order, none twice.
func checkListForm[T cmp.Ordered](c *ValueCheck, at At, max256, sortedUnique Law, values []T) {
	if len(values) > 256 {
		c.law(max256, at)
	}
	for i := 1; i < len(values); i++ {
		if values[i-1] >= values[i] {
			c.law(sortedUnique, at)
			return
		}
	}
}

func checkCases[E ~int32](c *ValueCheck, at At, values []E, first, last E) {
	for i, v := range values {
		if !caseOf(v, first, last) {
			c.notOfType(at.I(i))
		}
	}
}

func (s *AuthzSpaceSelector) checkValue(c *ValueCheck, at At) {
	// The old policy encoding represents all spaces with an empty exclusion
	// list. Replay still evaluates existing exclusions, new writes cannot add them.
	if len(s.AllSpacesExcluding.Value.Values) != 0 {
		c.notOfType(at.F(2))
	}
	scope := AuthzSpaceScope{ExactSpaces: s.ExactSpaces, AllSpaces: s.AllSpacesExcluding.Present}
	scope.checkValue(c, at)
}

func (e *AuthzEffect) checkValue(c *ValueCheck, at At) {
	if e.Value.Allow == nil && e.Value.Deny == nil {
		c.notOfType(at)
	}
}

// Go stores system values under ID zero. Only named spaces can be selected.
func checkNamedSpaces(c *ValueCheck, at At, ids []uint64, empty Law) {
	if len(ids) == 0 {
		c.law(empty, at)
	}
	for i, id := range ids {
		if id == 0 {
			c.law(LawReferencesNamedExistsWhenWritten, at.I(i))
		}
	}
}

func (s *AuthzSpaceScope) checkValue(c *ValueCheck, at At) {
	if s.AllSpaces == s.ExactSpaces.Present {
		c.law(LawAuthzSpaceSelectorOneOrTheOther, at)
	}
	if s.ExactSpaces.Present {
		checkNamedSpaces(c, at.F(1), s.ExactSpaces.Value.Values, LawAuthzSpaceSelectorExactSpacesNotEmpty)
	}
}

func permissions[E ~int32](c *ValueCheck, at At, law Law, values []E, last E, reserved ...E) {
	if len(values) == 0 {
		c.law(law, at)
	}
	for i, v := range values {
		if v < 1 || v > last || slices.Contains(reserved, v) {
			c.notOfType(at.I(i))
		}
		if slices.Contains(values[:i], v) {
			c.law(law, at.I(i))
		}
	}
}

func checkDeployments(c *ValueCheck, at At, values *AuthzDeploymentValues) {
	if len(values.Values) == 0 {
		c.law(LawAuthzDeploymentValuesValuesNotEmpty, at.F(1))
	}
}

func (s *AuthzTemplateSpaceScope) checkValue(c *ValueCheck, at At) {
	switch v := s.Value; {
	case v.Argument != nil:
		lawPositiveU32(c, at.Alt(1).F(1), v.Argument.ArgumentID)
	case v.Spaces != nil:
		v.Spaces.checkValue(c, at.Alt(2))
	default:
		c.notOfType(at)
	}
}

func (r *AuthzRule) checkValue(c *ValueCheck, at At) {
	r.Effect.checkValue(c, at.F(1))
	k := r.Kind.Value
	if r.Effect.Value.Deny != nil && k.Access != nil {
		c.law(LawAuthzRuleCannotDenyAccess, at.F(2))
	}
	law := LawAuthzRulePermissionsStatedOnce
	switch {
	case k.Deployment != nil:
		item := k.Deployment
		path := at.F(2).Alt(1)
		permissions(c, path.F(1), law, item.Permissions, AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_PRIVILEGED_PORTS)
		scope := path.F(2)
		switch v := item.Scope.Value; {
		case v.Spaces != nil:
			v.Spaces.checkValue(c, scope.Alt(1))
		case v.Deployments != nil:
			checkDeployments(c, scope.Alt(2), v.Deployments)
		default:
			c.notOfType(scope)
		}
	case k.Secret != nil:
		item := k.Secret
		path := at.F(2).Alt(2)
		permissions(c, path.F(1), law, item.Permissions, AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_DELETE, 3, 5)
		item.Spaces.checkValue(c, path.F(2))
	case k.PlainValue != nil:
		item := k.PlainValue
		path := at.F(2).Alt(3)
		permissions(c, path.F(1), law, item.Permissions, AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_DELETE)
		item.Spaces.checkValue(c, path.F(2))
	case k.Asset != nil:
		item := k.Asset
		path := at.F(2).Alt(4)
		permissions(c, path.F(1), law, item.Permissions, AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_DELETE)
		item.Spaces.checkValue(c, path.F(2))
	case k.NetworkPolicy != nil:
		item := k.NetworkPolicy
		path := at.F(2).Alt(5)
		permissions(c, path.F(1), law, item.Permissions, AuthzNetworkPolicyPermission_AUTHZ_NETWORK_POLICY_PERMISSION_MANAGE)
	case k.ServiceAccount != nil:
		item := k.ServiceAccount
		path := at.F(2).Alt(6)
		permissions(c, path.F(1), law, item.Permissions, AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_RUN_AS)
		if item.ServiceAccounts.Present && len(item.ServiceAccounts.Value.Values) == 0 {
			c.law(LawAuthzServiceAccountRuleServiceAccountsNotEmpty, path.F(2))
		}
	case k.Node != nil:
		item := k.Node
		path := at.F(2).Alt(7)
		permissions(c, path.F(1), law, item.Permissions, AuthzNodePermission_AUTHZ_NODE_PERMISSION_UPGRADE)
	case k.Space != nil:
		item := k.Space
		path := at.F(2).Alt(8)
		permissions(c, path.F(1), law, item.Permissions, AuthzSpacePermission_AUTHZ_SPACE_PERMISSION_MANAGE)
	case k.NodeAccessPolicy != nil:
		item := k.NodeAccessPolicy
		path := at.F(2).Alt(9)
		permissions(c, path.F(1), law, item.Permissions, AuthzNodeAccessPolicyPermission_AUTHZ_NODE_ACCESS_POLICY_PERMISSION_MANAGE)
	case k.SpaceDomainPolicy != nil:
		item := k.SpaceDomainPolicy
		path := at.F(2).Alt(10)
		permissions(c, path.F(1), law, item.Permissions, AuthzSpaceDomainPolicyPermission_AUTHZ_SPACE_DOMAIN_POLICY_PERMISSION_MANAGE)
	case k.Cluster != nil:
		item := k.Cluster
		path := at.F(2).Alt(11)
		permissions(c, path.F(1), law, item.Permissions, AuthzClusterPermission_AUTHZ_CLUSTER_PERMISSION_CONFIGURE)
	case k.User != nil:
		item := k.User
		path := at.F(2).Alt(12)
		permissions(c, path.F(1), law, item.Permissions, AuthzUserPermission_AUTHZ_USER_PERMISSION_VIEW)
	case k.Access != nil:
		item := k.Access
		path := at.F(2).Alt(13)
		permissions(c, path.F(1), law, item.Permissions, AuthzAccessPermission_AUTHZ_ACCESS_PERMISSION_WRITE)
	default:
		c.notOfType(at.F(2))
	}
}

func (r *AuthzTemplateRule) checkValue(c *ValueCheck, at At) {
	r.Effect.checkValue(c, at.F(1))
	k := r.Kind.Value
	if r.Effect.Value.Deny != nil && k.Access != nil {
		c.law(LawAuthzTemplateRuleCannotDenyAccess, at.F(2))
	}
	law := LawAuthzTemplateRulePermissionsStatedOnce
	switch {
	case k.Deployment != nil:
		item := k.Deployment
		path := at.F(2).Alt(1)
		permissions(c, path.F(1), law, item.Permissions, AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_PRIVILEGED_PORTS)
		scope := path.F(2)
		switch v := item.Scope.Value; {
		case v.Argument != nil:
			lawPositiveU32(c, scope.Alt(1).F(1), v.Argument.ArgumentID)
		case v.Spaces != nil:
			v.Spaces.checkValue(c, scope.Alt(2))
		case v.Deployments != nil:
			checkDeployments(c, scope.Alt(3), v.Deployments)
		default:
			c.notOfType(scope)
		}
	case k.Secret != nil:
		item := k.Secret
		path := at.F(2).Alt(2)
		permissions(c, path.F(1), law, item.Permissions, AuthzSecretPermission_AUTHZ_SECRET_PERMISSION_DELETE, 3, 5)
		item.Spaces.checkValue(c, path.F(2))
	case k.PlainValue != nil:
		item := k.PlainValue
		path := at.F(2).Alt(3)
		permissions(c, path.F(1), law, item.Permissions, AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_DELETE)
		item.Spaces.checkValue(c, path.F(2))
	case k.Asset != nil:
		item := k.Asset
		path := at.F(2).Alt(4)
		permissions(c, path.F(1), law, item.Permissions, AuthzAssetPermission_AUTHZ_ASSET_PERMISSION_DELETE)
		item.Spaces.checkValue(c, path.F(2))
	case k.NetworkPolicy != nil:
		item := k.NetworkPolicy
		path := at.F(2).Alt(5)
		permissions(c, path.F(1), law, item.Permissions, AuthzNetworkPolicyPermission_AUTHZ_NETWORK_POLICY_PERMISSION_MANAGE)
	case k.ServiceAccount != nil:
		item := k.ServiceAccount
		path := at.F(2).Alt(6)
		permissions(c, path.F(1), law, item.Permissions, AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_RUN_AS)
		if item.ServiceAccounts.Present {
			switch v := item.ServiceAccounts.Value.Value; {
			case v.Argument != nil:
				lawPositiveU32(c, path.F(2).Alt(1).F(1), v.Argument.ArgumentID)
			case v.ServiceAccounts != nil:
				if len(v.ServiceAccounts.Values) == 0 {
					c.law(LawAuthzServiceAccountValuesValuesNotEmpty, path.F(2).Alt(2).F(1))
				}
			default:
				c.notOfType(path.F(2))
			}
		}
	case k.Node != nil:
		item := k.Node
		path := at.F(2).Alt(7)
		permissions(c, path.F(1), law, item.Permissions, AuthzNodePermission_AUTHZ_NODE_PERMISSION_UPGRADE)
	case k.Space != nil:
		item := k.Space
		path := at.F(2).Alt(8)
		permissions(c, path.F(1), law, item.Permissions, AuthzSpacePermission_AUTHZ_SPACE_PERMISSION_MANAGE)
	case k.NodeAccessPolicy != nil:
		item := k.NodeAccessPolicy
		path := at.F(2).Alt(9)
		permissions(c, path.F(1), law, item.Permissions, AuthzNodeAccessPolicyPermission_AUTHZ_NODE_ACCESS_POLICY_PERMISSION_MANAGE)
	case k.SpaceDomainPolicy != nil:
		item := k.SpaceDomainPolicy
		path := at.F(2).Alt(10)
		permissions(c, path.F(1), law, item.Permissions, AuthzSpaceDomainPolicyPermission_AUTHZ_SPACE_DOMAIN_POLICY_PERMISSION_MANAGE)
	case k.Cluster != nil:
		item := k.Cluster
		path := at.F(2).Alt(11)
		permissions(c, path.F(1), law, item.Permissions, AuthzClusterPermission_AUTHZ_CLUSTER_PERMISSION_CONFIGURE)
	case k.User != nil:
		item := k.User
		path := at.F(2).Alt(12)
		permissions(c, path.F(1), law, item.Permissions, AuthzUserPermission_AUTHZ_USER_PERMISSION_VIEW)
	case k.Access != nil:
		item := k.Access
		path := at.F(2).Alt(13)
		permissions(c, path.F(1), law, item.Permissions, AuthzAccessPermission_AUTHZ_ACCESS_PERMISSION_WRITE)
	default:
		c.notOfType(at.F(2))
	}
}

func (r *AuthzTemplateRule) argument() (*AuthzArgument, uint64) {
	switch k := r.Kind.Value; {
	case k.Deployment != nil:
		return k.Deployment.Scope.Value.Argument, 1
	case k.Secret != nil:
		return k.Secret.Spaces.Value.Argument, 2
	case k.PlainValue != nil:
		return k.PlainValue.Spaces.Value.Argument, 3
	case k.Asset != nil:
		return k.Asset.Spaces.Value.Argument, 4
	case k.ServiceAccount != nil:
		return k.ServiceAccount.ServiceAccounts.Value.Value.Argument, 6
	}
	return nil, 0
}

func (s *AuthzGrantTemplateSpec) checkValue(c *ValueCheck, at At) {
	arguments, rules := at.F(1), at.F(2)
	ids := map[uint32]int{}
	names := map[string]int{}
	for i := range s.Arguments {
		ids[s.Arguments[i].ID]++
		names[s.Arguments[i].Name]++
	}
	used := map[uint32]bool{}
	for i := range s.Rules {
		a, tag := s.Rules[i].argument()
		if a == nil {
			continue
		}
		used[a.ArgumentID] = true
		declared := slices.ContainsFunc(s.Arguments, func(input AuthzTemplateArgument) bool {
			if input.ID != a.ArgumentID {
				return false
			}
			switch input.Kind {
			case AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE:
				return tag != 6
			case AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_DEPLOYMENT:
				return tag == 1
			case AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SERVICE_ACCOUNT:
				return tag == 6
			}
			return false
		})
		if !declared {
			c.law(LawAuthzGrantTemplateSpecArgumentsDeclared, rules.I(i).F(2).Alt(tag).F(2).Alt(1))
		}
	}
	for i := range s.Arguments {
		a, arg := &s.Arguments[i], arguments.I(i)
		lawPositiveU32(c, arg.F(1), a.ID)
		lawIdentifier(c, arg.F(2), a.Name)
		if !caseOf(a.Kind, AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE, AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SERVICE_ACCOUNT) {
			c.notOfType(arg.F(3))
		}
		if ids[a.ID] != 1 {
			c.law(LawAuthzGrantTemplateSpecArgumentIdsUnique, arg)
		}
		if names[a.Name] != 1 {
			c.law(LawAuthzGrantTemplateSpecArgumentNamesUnique, arg)
		}
		if !used[a.ID] {
			c.law(LawAuthzGrantTemplateSpecArgumentsUsed, arg)
		}
	}
	if len(s.Rules) == 0 {
		c.law(LawAuthzGrantTemplateSpecRulesNotEmpty, rules)
	}
	for i := range s.Rules {
		s.Rules[i].checkValue(c, rules.I(i))
	}
}

func (t *AuthzGrantTemplate) checkValue(c *ValueCheck, at At) {
	lawIdentifier(c, at.F(2), t.Name)
	t.Spec.checkValue(c, at.F(4))
}

func (b *AuthzArgumentBinding) checkValue(c *ValueCheck, at At) {
	lawPositiveU32(c, at.F(1), b.ArgumentID)
	values := at.F(2)
	switch v := b.Values.Value; {
	case v.Spaces != nil:
		checkNamedSpaces(c, values.Alt(1).F(1), v.Spaces.Values, LawAuthzSpaceValuesValuesNotEmpty)
	case v.Deployments != nil:
		checkDeployments(c, values.Alt(2), v.Deployments)
	case v.ServiceAccounts != nil:
		if len(v.ServiceAccounts.Values) == 0 {
			c.law(LawAuthzServiceAccountValuesValuesNotEmpty, values.Alt(3).F(1))
		}
	default:
		c.notOfType(values)
	}
}

func (s *AuthzUserSelector) checkValue(c *ValueCheck, at At) {
	set := 0
	for _, present := range []bool{s.ExactUsers.Present, s.AllUsersExcluding.Present, s.ExactServiceAccounts.Present} {
		if present {
			set++
		}
	}
	if set != 1 {
		c.law(LawAuthzUserSelectorOneOrTheOther, at)
	}
	if s.ExactUsers.Present && len(s.ExactUsers.Value.Values) == 0 {
		c.law(LawAuthzUserSelectorExactUsersNotEmpty, at.F(1))
	}
	if s.ExactServiceAccounts.Present && len(s.ExactServiceAccounts.Value.Values) == 0 {
		c.law(LawAuthzUserSelectorExactServiceAccountsNotEmpty, at.F(3))
	}
	seen := map[uint64]bool{}
	for tag, list := range [][]uint64{s.ExactUsers.Value.Values, s.AllUsersExcluding.Value.Values} {
		for i, id := range list {
			if seen[id] {
				c.law(LawAuthzUserSelectorUsersDistinct, at.F(uint64(tag+1)).I(i))
			}
			seen[id] = true
		}
	}
	accounts := map[uint64]bool{}
	for i, id := range s.ExactServiceAccounts.Value.Values {
		if accounts[id] {
			c.law(LawAuthzUserSelectorServiceAccountsDistinct, at.F(3).I(i))
		}
		accounts[id] = true
	}
}

func (g *AuthzGrant) checkValue(c *ValueCheck, at At) {
	if g.Name.Present {
		lawIdentifier(c, at.F(2), g.Name.Value)
	}
	if !caseOf(g.Builtin, AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE, AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY) {
		c.notOfType(at.F(4))
	}
	if g.Builtin != AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE && g.Disabled {
		c.law(LawAuthzGrantBuiltinAlwaysEnabled, at.F(3))
	}
	g.Users.checkValue(c, at.F(5))
	switch v := g.Grant.Value; {
	case v.Rules != nil:
		path := at.F(6).Alt(1).F(1)
		if len(v.Rules.Rules) == 0 {
			c.law(LawAuthzRulesRulesNotEmpty, path)
		}
		for i := range v.Rules.Rules {
			v.Rules.Rules[i].checkValue(c, path.I(i))
		}
	case v.Template != nil:
		for i := range v.Template.Args {
			v.Template.Args[i].checkValue(c, at.F(6).Alt(2).F(2).I(i))
		}
	default:
		c.notOfType(at.F(6))
	}
}

func (p *NetworkPolicyPeer) checkValue(c *ValueCheck, at At) {
	if p.Target.Value.Space == nil && p.Target.Value.Deployment == nil {
		c.notOfType(at.F(1))
	}
}

func (p *NetworkPolicy) checkValue(c *ValueCheck, at At) {
	if p.Action != NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW {
		c.notOfType(at.F(2))
	}
	p.Source.checkValue(c, at.F(3))
	p.Destination.checkValue(c, at.F(4))
	for i := range p.Ports {
		m, port := &p.Ports[i], at.F(5).I(i)
		if !caseOf(m.Protocol, NetProtocol_NET_PROTOCOL_TCP, NetProtocol_NET_PROTOCOL_UDP) {
			c.notOfType(port.F(1))
		}
		lawPort(c, port.F(2).F(1), m.Range.Start)
		lawPort(c, port.F(2).F(2), m.Range.End)
		if m.Range.Start > m.Range.End {
			c.law(LawPortRangeOrdered, port.F(2))
		}
	}
}

func (s *DomainSelector) checkValue(c *ValueCheck, at At) {
	checkSelector(c, at, selectorLaws{LawDomainSelectorOneOrTheOther, LawDomainSelectorExactDomainsNotEmpty},
		s.ExactDomains, s.AllDomainsExcluding, len(s.ExactDomains.Value.Values))
	for tag, list := range [][]string{s.ExactDomains.Value.Values, s.AllDomainsExcluding.Value.Values} {
		field := at.F(uint64(tag + 1))
		for i, v := range list {
			lawDomainPattern(c, field.I(i), v)
		}
		checkListForm(c, field, LawDomainSelectorMax256Values, LawDomainSelectorSortedUnique, list)
	}
}

func (p *SpaceDomainPolicy) checkValue(c *ValueCheck, at At) {
	lawName(c, at.F(2), p.Name)
	rule := at.F(4)
	if p.Rule.Effect.Value.Allow == nil && p.Rule.Effect.Value.Deny == nil {
		c.notOfType(rule.F(1))
	}
	sel, spaces := rule.F(2), &p.Rule.Selector.Spaces
	spaces.checkValue(c, sel.F(1))
	checkListForm(c, sel.F(1).F(1), LawSpaceDomainSelectorSpacesMax256Values, LawSpaceDomainSelectorSpacesSortedUnique, spaces.ExactSpaces.Value.Values)
	p.Rule.Selector.Domains.checkValue(c, sel.F(2))
}

func (s *NodeSelector) checkValue(c *ValueCheck, at At) {
	checkSelector(c, at, selectorLaws{LawNodeSelectorOneOrTheOther, LawNodeSelectorExactNodesNotEmpty},
		s.ExactNodes, s.AllNodesExcluding, len(s.ExactNodes.Value.Values))
	checkListForm(c, at.F(1), LawNodeSelectorMax256Values, LawNodeSelectorSortedUnique, s.ExactNodes.Value.Values)
	checkListForm(c, at.F(2), LawNodeSelectorMax256Values, LawNodeSelectorSortedUnique, s.AllNodesExcluding.Value.Values)
}

func (s *NodePermissionSelector) checkValue(c *ValueCheck, at At) {
	checkSelector(c, at, selectorLaws{LawNodePermissionSelectorOneOrTheOther, LawNodePermissionSelectorExactPermissionsNotEmpty},
		s.ExactPermissions, s.AllPermissionsExcluding, len(s.ExactPermissions.Value.Values))
	for tag, list := range [][]NodePermission{s.ExactPermissions.Value.Values, s.AllPermissionsExcluding.Value.Values} {
		field := at.F(uint64(tag + 1))
		checkCases(c, field, list, NodePermission_NODE_PERMISSION_RUN_DEPLOYMENTS, NodePermission_NODE_PERMISSION_RUN_DEPLOYMENTS)
		checkListForm(c, field, LawNodePermissionSelectorMax256Values, LawNodePermissionSelectorSortedUnique, list)
	}
}

func (p *NodeAccessPolicy) checkValue(c *ValueCheck, at At) {
	lawName(c, at.F(2), p.Name)
	if !caseOf(p.Builtin, NodeAccessBuiltin_NODE_ACCESS_BUILTIN_NONE, NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT) {
		c.notOfType(at.F(4))
	}
	p.Nodes.checkValue(c, at.F(5))
	rule := at.F(6)
	if p.Rule.Effect.Value.Allow == nil && p.Rule.Effect.Value.Deny == nil {
		c.notOfType(rule.F(1))
	}
	sel, spaces := rule.F(2), &p.Rule.Selector.Spaces
	p.Rule.Selector.Permissions.checkValue(c, sel.F(1))
	spaces.checkValue(c, sel.F(2))
	checkListForm(c, sel.F(2).F(1), LawNodeAccessSelectorSpacesMax256Values, LawNodeAccessSelectorSpacesSortedUnique, spaces.ExactSpaces.Value.Values)
}

func (s *StringSetting) checkValue(c *ValueCheck, at At) {
	switch v := s.Value.Value; {
	case v.Literal != nil:
	case v.PlainValueRef != nil:
		v.PlainValueRef.checkValue(c, at.F(1).Alt(2))
	default:
		c.notOfType(at.F(1))
	}
}

func (s *BoolSetting) checkValue(c *ValueCheck, at At) {
	switch v := s.Value.Value; {
	case v.Literal != nil:
	case v.PlainValueRef != nil:
		v.PlainValueRef.checkValue(c, at.F(1).Alt(2))
	default:
		c.notOfType(at.F(1))
	}
}

func checkSecretRef(c *ValueCheck, at At, r Maybe[SecretRef]) {
	if r.Present {
		r.Value.checkValue(c, at)
	}
}

func (s *ClusterSettings) checkValue(c *ValueCheck, at At) {
	httpWeb := at.F(1)
	s.HttpWeb.Enabled.checkValue(c, httpWeb.F(1))
	s.HttpWeb.Listen.checkValue(c, httpWeb.F(2))
	httpsWeb := at.F(2)
	s.HttpsWeb.Enabled.checkValue(c, httpsWeb.F(1))
	s.HttpsWeb.Listen.checkValue(c, httpsWeb.F(2))
	s.HttpsWeb.TlsSelfManaged.checkValue(c, httpsWeb.F(3))
	checkSecretRef(c, httpsWeb.F(4), s.HttpsWeb.TlsCertPem)
	s.HttpsWeb.AcmeHosts.checkValue(c, httpsWeb.F(5))
	s.HttpsWeb.AcmeEmail.checkValue(c, httpsWeb.F(6))
	cluster := at.F(3)
	s.Cluster.Listen.checkValue(c, cluster.F(1))
	checkSecretRef(c, at.F(4).F(1), s.Repo.GithubToken)
	backup := at.F(5)
	s.Backup.Enabled.checkValue(c, backup.F(1))
	s.Backup.S3AccessKeyID.checkValue(c, backup.F(2))
	checkSecretRef(c, backup.F(3), s.Backup.S3SecretAccessKey)
	s.Backup.S3Bucket.checkValue(c, backup.F(4))
	s.Backup.S3Path.checkValue(c, backup.F(5))
	s.Backup.S3Region.checkValue(c, backup.F(6))
	s.Backup.S3Endpoint.checkValue(c, backup.F(7))
	large := at.F(6)
	s.LargeAssets.UseSeparateS3.checkValue(c, large.F(1))
	s.LargeAssets.S3AccessKeyID.checkValue(c, large.F(2))
	checkSecretRef(c, large.F(3), s.LargeAssets.S3SecretAccessKey)
	s.LargeAssets.S3Bucket.checkValue(c, large.F(4))
	s.LargeAssets.S3Path.checkValue(c, large.F(5))
	s.LargeAssets.S3Region.checkValue(c, large.F(6))
	s.LargeAssets.S3Endpoint.checkValue(c, large.F(7))
	s.LargeAssets.KeepLocalCopy.checkValue(c, large.F(8))
	auth := at.F(7)
	s.Auth.PasswordLoginEnabled.checkValue(c, auth.F(1))
	s.Auth.RequirePasskey.checkValue(c, auth.F(2))
	archive := at.F(8)
	s.Archive.Enabled.checkValue(c, archive.F(1))
	s.Archive.S3Path.checkValue(c, archive.F(2))
}

func (s *SystemConfig) checkValue(c *ValueCheck, at At) {
	if s.ID != 1 {
		c.law(LawSingletonIdOne, at.F(1))
	}
	s.Settings.checkValue(c, at.F(2))
	if len(s.NetworkUlaPrefix) != 6 {
		c.notOfType(at.F(4))
	} else if s.NetworkUlaPrefix[0] != 253 {
		c.law(LawSystemConfigLocallyAssignedUla, at.F(4))
	}
}
