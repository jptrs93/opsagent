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

func checkVerbs(c *ValueCheck, at At, values []AuthzVerb) {
	checkCases(c, at, values, AuthzVerb_AUTHZ_VERB_CREATE, AuthzVerb_AUTHZ_VERB_RUN_AS)
}

func checkEntityKinds(c *ValueCheck, at At, values []AuthzEntityKind) {
	checkCases(c, at, values, AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE, AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT)
}

func checkEntityRefs(c *ValueCheck, at At, values []AuthzEntityRef) {
	for i := range values {
		if t := values[i].Target.Value; !t.Present || t.Value.Deployment == nil && t.Value.ServiceAccount == nil {
			c.notOfType(at.I(i).F(1))
		}
	}
}

func (s *AuthzPermissionSelector) checkValue(c *ValueCheck, at At) {
	checkSelector(c, at, selectorLaws{LawAuthzPermissionSelectorOneOrTheOther, LawAuthzPermissionSelectorExactVerbsNotEmpty},
		s.ExactVerbs, s.AllVerbsExcluding, len(s.ExactVerbs.Value.Values))
	checkVerbs(c, at.F(1), s.ExactVerbs.Value.Values)
	checkVerbs(c, at.F(2), s.AllVerbsExcluding.Value.Values)
}

func (s *AuthzSpaceSelector) checkValue(c *ValueCheck, at At) {
	checkSelector(c, at, selectorLaws{LawAuthzSpaceSelectorOneOrTheOther, LawAuthzSpaceSelectorExactSpacesNotEmpty},
		s.ExactSpaces, s.AllSpacesExcluding, len(s.ExactSpaces.Value.Values))
}

func (s *AuthzEntityTypeSelector) checkValue(c *ValueCheck, at At) {
	checkSelector(c, at, selectorLaws{LawAuthzEntityTypeSelectorOneOrTheOther, LawAuthzEntityTypeSelectorExactEntityTypesNotEmpty},
		s.ExactEntityTypes, s.AllEntityTypesExcluding, len(s.ExactEntityTypes.Value.Values))
	checkEntityKinds(c, at.F(1), s.ExactEntityTypes.Value.Values)
	checkEntityKinds(c, at.F(2), s.AllEntityTypesExcluding.Value.Values)
}

func (s *AuthzEntityRefSelector) checkValue(c *ValueCheck, at At) {
	checkSelector(c, at, selectorLaws{LawAuthzEntityRefSelectorOneOrTheOther, LawAuthzEntityRefSelectorExactEntityRefsNotEmpty},
		s.ExactEntityRefs, s.AllEntityRefsExcluding, len(s.ExactEntityRefs.Value.Values))
	checkEntityRefs(c, at.F(1), s.ExactEntityRefs.Value.Values)
	checkEntityRefs(c, at.F(2), s.AllEntityRefsExcluding.Value.Values)
}

// deniesAccess reports whether a deny with these entity types reaches the
// access kind: by naming it, or by a list of exclusions that leaves it in.
func (s *AuthzEntityTypeSelector) deniesAccess() bool {
	access := AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
	return s.AllEntityTypesExcluding.Present && !slices.Contains(s.AllEntityTypesExcluding.Value.Values, access) ||
		slices.Contains(s.ExactEntityTypes.Value.Values, access)
}

func (e *AuthzEffect) checkValue(c *ValueCheck, at At) {
	if e.Value.Allow == nil && e.Value.Deny == nil {
		c.notOfType(at)
	}
}

func (r *AuthzRule) checkValue(c *ValueCheck, at At) {
	r.Effect.checkValue(c, at.F(1))
	sel := at.F(2)
	r.Selector.Permissions.checkValue(c, sel.F(1))
	r.Selector.Spaces.checkValue(c, sel.F(2))
	r.Selector.EntityTypes.checkValue(c, sel.F(3))
	r.Selector.EntityRefs.checkValue(c, sel.F(4))
	if r.Effect.Value.Deny != nil && r.Selector.EntityTypes.deniesAccess() {
		c.law(LawAuthzRuleCannotDenyAccess, sel.F(3))
	}
}

func (a *AuthzArgument) checkValue(c *ValueCheck, at At) { lawPositiveU32(c, at.F(1), a.ArgumentID) }

func (r *AuthzTemplateRule) checkValue(c *ValueCheck, at At) {
	r.Effect.checkValue(c, at.F(1))
	sel := at.F(2)
	switch v := r.Selector.Permissions.Value; {
	case v.Argument != nil:
		v.Argument.checkValue(c, sel.F(1).Alt(1))
	case v.Selector != nil:
		v.Selector.checkValue(c, sel.F(1).Alt(2))
	default:
		c.notOfType(sel.F(1))
	}
	switch v := r.Selector.Spaces.Value; {
	case v.Argument != nil:
		v.Argument.checkValue(c, sel.F(2).Alt(1))
	case v.Selector != nil:
		v.Selector.checkValue(c, sel.F(2).Alt(2))
	default:
		c.notOfType(sel.F(2))
	}
	switch v := r.Selector.EntityTypes.Value; {
	case v.Argument != nil:
		v.Argument.checkValue(c, sel.F(3).Alt(1))
	case v.Selector != nil:
		v.Selector.checkValue(c, sel.F(3).Alt(2))
		if r.Effect.Value.Deny != nil && v.Selector.deniesAccess() {
			c.law(LawAuthzTemplateRuleCannotDenyAccess, sel.F(3).Alt(2))
		}
	default:
		c.notOfType(sel.F(3))
	}
	switch v := r.Selector.EntityRefs.Value; {
	case v.Argument != nil:
		v.Argument.checkValue(c, sel.F(4).Alt(1))
	case v.Selector != nil:
		v.Selector.checkValue(c, sel.F(4).Alt(2))
	default:
		c.notOfType(sel.F(4))
	}
}

// uses is the arguments a rule of a template uses, each with the kind of
// the position that uses it and the tag of the position.
func (r *AuthzTemplateRule) uses() []templateUse {
	var out []templateUse
	if a := r.Selector.Permissions.Value.Argument; a != nil {
		out = append(out, templateUse{a.ArgumentID, AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION, 1})
	}
	if a := r.Selector.Spaces.Value.Argument; a != nil {
		out = append(out, templateUse{a.ArgumentID, AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE, 2})
	}
	if a := r.Selector.EntityTypes.Value.Argument; a != nil {
		out = append(out, templateUse{a.ArgumentID, AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_TYPE, 3})
	}
	if a := r.Selector.EntityRefs.Value.Argument; a != nil {
		out = append(out, templateUse{a.ArgumentID, AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_REF, 4})
	}
	return out
}

type templateUse struct {
	id       uint32
	kind     AuthzArgumentKind
	position uint64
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
		for _, u := range s.Rules[i].uses() {
			used[u.id] = true
			declared := slices.ContainsFunc(s.Arguments, func(a AuthzTemplateArgument) bool { return a.ID == u.id && a.Kind == u.kind })
			if !declared {
				c.law(LawAuthzGrantTemplateSpecArgumentsDeclared, rules.I(i).F(2).F(u.position).Alt(1))
			}
		}
	}
	for i := range s.Arguments {
		a, arg := &s.Arguments[i], arguments.I(i)
		lawPositiveU32(c, arg.F(1), a.ID)
		lawIdentifier(c, arg.F(2), a.Name)
		if !caseOf(a.Kind, AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION, AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_REF) {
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
	case v.Permissions != nil:
		if len(v.Permissions.Values) == 0 {
			c.law(LawAuthzPermissionValuesValuesNotEmpty, values.Alt(1).F(1))
		}
		checkVerbs(c, values.Alt(1).F(1), v.Permissions.Values)
	case v.Spaces != nil:
		if len(v.Spaces.Values) == 0 {
			c.law(LawAuthzSpaceValuesValuesNotEmpty, values.Alt(2).F(1))
		}
	case v.EntityTypes != nil:
		if len(v.EntityTypes.Values) == 0 {
			c.law(LawAuthzEntityValuesValuesNotEmpty, values.Alt(3).F(1))
		}
		checkEntityKinds(c, values.Alt(3).F(1), v.EntityTypes.Values)
	case v.EntityRefs != nil:
		if len(v.EntityRefs.Values) == 0 {
			c.law(LawAuthzReferenceValuesValuesNotEmpty, values.Alt(4).F(1))
		}
		checkEntityRefs(c, values.Alt(4).F(1), v.EntityRefs.Values)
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
	case v.Rule != nil:
		v.Rule.checkValue(c, at.F(6).Alt(1))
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
	checkListForm(c, sel.F(1).F(2), LawSpaceDomainSelectorSpacesMax256Values, LawSpaceDomainSelectorSpacesSortedUnique, spaces.AllSpacesExcluding.Value.Values)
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
	checkListForm(c, sel.F(2).F(2), LawNodeAccessSelectorSpacesMax256Values, LawNodeAccessSelectorSpacesSortedUnique, spaces.AllSpacesExcluding.Value.Values)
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
