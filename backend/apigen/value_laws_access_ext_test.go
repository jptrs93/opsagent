package apigen

import (
	"slices"
	"strconv"
	"strings"
	"testing"
)

func pathOf(p Path) string {
	var b strings.Builder
	for _, s := range p.Steps {
		switch s.Kind {
		case PathStepKind_PATH_STEP_KIND_FIELD:
			b.WriteString(".")
		case PathStepKind_PATH_STEP_KIND_INDEX:
			b.WriteString("#")
		case PathStepKind_PATH_STEP_KIND_ALTERNATIVE:
			b.WriteString("|")
		}
		b.WriteString(strconv.FormatUint(s.N, 10))
	}
	return b.String()
}

func pathsOf(vs Violations, l Law) []string {
	var out []string
	for i := range vs {
		if vs[i].Law.Law() == l {
			for _, p := range vs[i].Paths {
				out = append(out, pathOf(p))
			}
		}
	}
	return out
}

func notOfType(c ValueCheck) []string {
	out := make([]string, len(c.NotOfType))
	for i := range c.NotOfType {
		out[i] = pathOf(c.NotOfType[i])
	}
	return out
}

func allowEffect() AuthzEffect {
	return AuthzEffect{Value: AuthzEffectValueOneof{Allow: &AuthzAllow{}}}
}
func denyEffect() AuthzEffect { return AuthzEffect{Value: AuthzEffectValueOneof{Deny: &AuthzDeny{}}} }

func deploymentRef(id uint64) AuthzEntityRef {
	return AuthzEntityRef{Target: AuthzEntityRefTarget{Value: Some(AuthzEntityRefTargetValueOneof{Deployment: &id})}}
}

func everything() AuthzSelector {
	return AuthzSelector{
		Permissions: AuthzPermissionSelector{AllVerbsExcluding: Some(AuthzVerbList{})},
		Spaces:      AuthzSpaceSelector{AllSpacesExcluding: Some(SpaceIdList{})},
		EntityTypes: AuthzEntityTypeSelector{AllEntityTypesExcluding: Some(AuthzEntityKindList{})},
		EntityRefs:  AuthzEntityRefSelector{AllEntityRefsExcluding: Some(AuthzEntityRefList{})},
	}
}

func ruleGrant() *AuthzGrant {
	return &AuthzGrant{
		Name:  Some("admins"),
		Users: AuthzUserSelector{ExactUsers: Some(UserIdList{Values: []uint64{1, 2}})},
		Grant: AuthzGrantSource{Value: AuthzGrantSourceValueOneof{Rule: &AuthzRule{Effect: allowEffect(), Selector: everything()}}},
	}
}

func templateGrant() *AuthzGrant {
	g := ruleGrant()
	g.Grant = AuthzGrantSource{Value: AuthzGrantSourceValueOneof{Template: &AuthzTemplateGrant{TemplateID: 3, Args: []AuthzArgumentBinding{
		{ArgumentID: 1, Values: AuthzArgumentValues{Value: AuthzArgumentValuesValueOneof{Spaces: &AuthzSpaceValues{Values: []uint64{4}}}}},
		{ArgumentID: 2, Values: AuthzArgumentValues{Value: AuthzArgumentValuesValueOneof{Permissions: &AuthzPermissionValues{Values: []AuthzVerb{AuthzVerb_AUTHZ_VERB_VIEW}}}}},
	}}}}
	return g
}

func template() *AuthzGrantTemplate {
	return &AuthzGrantTemplate{Name: "space_admin", Spec: AuthzGrantTemplateSpec{
		Arguments: []AuthzTemplateArgument{{ID: 1, Name: "space", Kind: AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE}},
		Rules: []AuthzTemplateRule{{Effect: allowEffect(), Selector: AuthzTemplateSelector{
			Permissions: AuthzTemplatePermissionSelector{Value: AuthzTemplatePermissionSelectorValueOneof{Selector: &AuthzPermissionSelector{AllVerbsExcluding: Some(AuthzVerbList{})}}},
			Spaces:      AuthzTemplateSpaceSelector{Value: AuthzTemplateSpaceSelectorValueOneof{Argument: &AuthzArgument{ArgumentID: 1}}},
			EntityTypes: AuthzTemplateEntityTypeSelector{Value: AuthzTemplateEntityTypeSelectorValueOneof{Selector: &AuthzEntityTypeSelector{AllEntityTypesExcluding: Some(AuthzEntityKindList{})}}},
			EntityRefs:  AuthzTemplateEntityRefSelector{Value: AuthzTemplateEntityRefSelectorValueOneof{Selector: &AuthzEntityRefSelector{AllEntityRefsExcluding: Some(AuthzEntityRefList{})}}},
		}}},
	}}
}

func networkPolicy() *NetworkPolicy {
	return &NetworkPolicy{
		Action:      NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW,
		Source:      NetworkPolicyPeer{Target: NetworkPolicyPeerTarget{Value: NetworkPolicyPeerTargetValueOneof{Space: &SpacePeer{SpaceID: 2}}}},
		Destination: NetworkPolicyPeer{Target: NetworkPolicyPeerTarget{Value: NetworkPolicyPeerTargetValueOneof{Deployment: &DeploymentPeer{DeploymentID: 5}}}},
		Ports:       []NetPortMatch{{Protocol: NetProtocol_NET_PROTOCOL_TCP, Range: PortRange{Start: 80, End: 90}}},
	}
}

func domainPolicy() *SpaceDomainPolicy {
	return &SpaceDomainPolicy{Name: "public", Rule: SpaceDomainRule{
		Effect: SpaceDomainEffect{Value: SpaceDomainEffectValueOneof{Allow: &SpaceDomainAllow{}}},
		Selector: SpaceDomainSelector{
			Spaces:  AuthzSpaceSelector{ExactSpaces: Some(SpaceIdList{Values: []uint64{1, 2}})},
			Domains: DomainSelector{ExactDomains: Some(DomainList{Values: []string{"*.example.com", "example.com"}})},
		},
	}}
}

func nodePolicy() *NodeAccessPolicy {
	return &NodeAccessPolicy{Name: "workers",
		Nodes: NodeSelector{ExactNodes: Some(NodeIdList{Values: []uint64{1, 2}})},
		Rule: NodeAccessRule{
			Effect: NodeAccessEffect{Value: NodeAccessEffectValueOneof{Allow: &NodeAccessAllow{}}},
			Selector: NodeAccessSelector{
				Permissions: NodePermissionSelector{ExactPermissions: Some(NodePermissionList{Values: []NodePermission{NodePermission_NODE_PERMISSION_RUN_DEPLOYMENTS}})},
				Spaces:      AuthzSpaceSelector{AllSpacesExcluding: Some(SpaceIdList{})},
			},
		},
	}
}

func stringSetting(s string) StringSetting {
	return StringSetting{Value: StringSettingValue{Value: StringSettingValueValueOneof{Literal: &s}}}
}

func boolSetting(b bool) BoolSetting {
	return BoolSetting{Value: BoolSettingValue{Value: BoolSettingValueValueOneof{Literal: &b}}}
}

func systemConfig() *SystemConfig {
	s, b := stringSetting(""), boolSetting(false)
	return &SystemConfig{ID: 1, NetworkUlaPrefix: []byte{0xfd, 1, 2, 3, 4, 5}, Settings: ClusterSettings{
		HttpWeb:     HttpWebSettings{Enabled: boolSetting(true), Listen: stringSetting(":8080")},
		HttpsWeb:    HttpsWebSettings{Enabled: b, Listen: s, TlsSelfManaged: b, AcmeHosts: s, AcmeEmail: s},
		Cluster:     ClusterListenSettings{Listen: s},
		Backup:      BackupSettings{Enabled: b, S3AccessKeyID: s, S3Bucket: s, S3Path: s, S3Region: s, S3Endpoint: s},
		LargeAssets: LargeAssetsSettings{UseSeparateS3: b, S3AccessKeyID: s, S3Bucket: s, S3Path: s, S3Region: s, S3Endpoint: s, KeepLocalCopy: b},
		Auth:        AuthSettings{PasswordLoginEnabled: b, RequirePasskey: b},
		Archive:     ArchiveSettings{Enabled: b, S3Path: s},
	}}
}

func TestTheBaseValuesOfTheAccessTypesBreakNothing(t *testing.T) {
	for name, e := range map[string]*CoreEntity{
		"a grant of a rule":     entity(CoreEntityValueOneof{AuthzGrant: ruleGrant()}),
		"a grant of a template": entity(CoreEntityValueOneof{AuthzGrant: templateGrant()}),
		"a template":            entity(CoreEntityValueOneof{AuthzGrantTemplate: template()}),
		"a network policy":      entity(CoreEntityValueOneof{NetworkPolicy: networkPolicy()}),
		"a domain policy":       entity(CoreEntityValueOneof{SpaceDomainPolicy: domainPolicy()}),
		"a node access policy":  entity(CoreEntityValueOneof{NodeAccessPolicy: nodePolicy()}),
		"the system config":     entity(CoreEntityValueOneof{SystemConfig: systemConfig()}),
	} {
		if c := e.CheckValue(); !c.OK() {
			t.Errorf("%s: laws %v, not of type %v", name, lawsOf(c.Laws), notOfType(c))
		}
	}
}

type accessCase struct {
	name      string
	entity    *CoreEntity
	laws      []string
	notOfType []string
}

func runAccessCases(t *testing.T, cases []accessCase) {
	t.Helper()
	for _, tc := range cases {
		c := tc.entity.CheckValue()
		if got := lawsOf(c.Laws); !slices.Equal(got, tc.laws) {
			t.Errorf("%s: laws = %v, want %v", tc.name, got, tc.laws)
		}
		if got := notOfType(c); !slices.Equal(got, tc.notOfType) {
			t.Errorf("%s: not of type = %v, want %v", tc.name, got, tc.notOfType)
		}
	}
}

func TestValueLawsOfAGrant(t *testing.T) {
	grant := func(change func(g *AuthzGrant)) *CoreEntity {
		g := ruleGrant()
		change(g)
		return entity(CoreEntityValueOneof{AuthzGrant: g})
	}
	bound := func(change func(g *AuthzTemplateGrant)) *CoreEntity {
		g := templateGrant()
		change(g.Grant.Value.Template)
		return entity(CoreEntityValueOneof{AuthzGrant: g})
	}
	access := AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
	runAccessCases(t, []accessCase{
		{"a grant of service accounts", grant(func(g *AuthzGrant) {
			g.Users = AuthzUserSelector{ExactServiceAccounts: Some(ServiceAccountIdList{Values: []uint64{1, 2}})}
		}), nil, nil},
		{"users and service accounts", grant(func(g *AuthzGrant) {
			g.Users.ExactServiceAccounts = Some(ServiceAccountIdList{Values: []uint64{1}})
		}), []string{"core.value.AuthzUserSelector@C13.1"}, nil},
		{"no service account", grant(func(g *AuthzGrant) {
			g.Users = AuthzUserSelector{ExactServiceAccounts: Some(ServiceAccountIdList{})}
		}), []string{"core.value.AuthzUserSelector@C13.4"}, nil},
		{"a service account named twice", grant(func(g *AuthzGrant) {
			g.Users = AuthzUserSelector{ExactServiceAccounts: Some(ServiceAccountIdList{Values: []uint64{3, 3}})}
		}), []string{"core.value.AuthzUserSelector@C13.5"}, nil},
		{"a rule that names a service account", grant(func(g *AuthzGrant) {
			s := &g.Grant.Value.Rule.Selector
			s.Permissions = AuthzPermissionSelector{ExactVerbs: Some(AuthzVerbList{Values: []AuthzVerb{AuthzVerb_AUTHZ_VERB_RUN_AS}})}
			s.EntityTypes = AuthzEntityTypeSelector{ExactEntityTypes: Some(AuthzEntityKindList{Values: []AuthzEntityKind{AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT}})}
			account := uint64(7)
			s.EntityRefs = AuthzEntityRefSelector{ExactEntityRefs: Some(AuthzEntityRefList{Values: []AuthzEntityRef{
				{Target: AuthzEntityRefTarget{Value: Some(AuthzEntityRefTargetValueOneof{ServiceAccount: &account})}}}})}
		}), nil, nil},
		{"no name", grant(func(g *AuthzGrant) { g.Name = Maybe[string]{} }), nil, nil},
		{"an empty name", grant(func(g *AuthzGrant) { g.Name = Some("") }), []string{"core.value.Identifier@S12.2"}, nil},
		{"a name in upper case of 65 characters", grant(func(g *AuthzGrant) { g.Name = Some(strings.Repeat("A", 65)) }),
			[]string{"core.value.Identifier@S12.1", "core.value.Identifier@S12.2"}, nil},
		{"a built-in that is disabled", grant(func(g *AuthzGrant) {
			g.Builtin, g.Disabled = AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY, true
		}), []string{"core.value.AuthzGrant@R13.1"}, nil},
		{"a built-in that is no case", grant(func(g *AuthzGrant) { g.Builtin = 2 }), nil, []string{".4"}},
		{"both user lists", grant(func(g *AuthzGrant) { g.Users.AllUsersExcluding = Some(UserIdList{}) }), []string{"core.value.AuthzUserSelector@C13.1"}, nil},
		{"no user list", grant(func(g *AuthzGrant) { g.Users = AuthzUserSelector{} }), []string{"core.value.AuthzUserSelector@C13.1"}, nil},
		{"an empty exact user list", grant(func(g *AuthzGrant) { g.Users.ExactUsers = Some(UserIdList{}) }), []string{"core.value.AuthzUserSelector@C13.2"}, nil},
		{"a user twice", grant(func(g *AuthzGrant) { g.Users.ExactUsers = Some(UserIdList{Values: []uint64{1, 2, 1}}) }), []string{"core.value.AuthzUserSelector@C13.3"}, nil},
		{"no source", grant(func(g *AuthzGrant) { g.Grant = AuthzGrantSource{} }), nil, []string{".6"}},
		{"a rule with no effect", grant(func(g *AuthzGrant) { g.Grant.Value.Rule.Effect = AuthzEffect{} }), nil, []string{".6|1.1"}},
		{"a rule with empty selectors", grant(func(g *AuthzGrant) { g.Grant.Value.Rule.Selector = AuthzSelector{} }), []string{
			"core.value.AuthzEntityRefSelector@C8.1", "core.value.AuthzEntityTypeSelector@C7.1",
			"core.value.AuthzPermissionSelector@C5.1", "core.value.AuthzSpaceSelector@C6.1"}, nil},
		{"empty exact lists", grant(func(g *AuthzGrant) {
			g.Grant.Value.Rule.Selector = AuthzSelector{
				Permissions: AuthzPermissionSelector{ExactVerbs: Some(AuthzVerbList{})},
				Spaces:      AuthzSpaceSelector{ExactSpaces: Some(SpaceIdList{})},
				EntityTypes: AuthzEntityTypeSelector{ExactEntityTypes: Some(AuthzEntityKindList{})},
				EntityRefs:  AuthzEntityRefSelector{ExactEntityRefs: Some(AuthzEntityRefList{})},
			}
		}), []string{"core.value.AuthzEntityRefSelector@C8.2", "core.value.AuthzEntityTypeSelector@C7.2",
			"core.value.AuthzPermissionSelector@C5.2", "core.value.AuthzSpaceSelector@C6.2"}, nil},
		{"a verb, a kind and a ref that are of no type", grant(func(g *AuthzGrant) {
			s := &g.Grant.Value.Rule.Selector
			s.Permissions = AuthzPermissionSelector{ExactVerbs: Some(AuthzVerbList{Values: []AuthzVerb{AuthzVerb_AUTHZ_VERB_VIEW, 0, 11}})}
			s.EntityTypes = AuthzEntityTypeSelector{AllEntityTypesExcluding: Some(AuthzEntityKindList{Values: []AuthzEntityKind{12}})}
			s.EntityRefs = AuthzEntityRefSelector{ExactEntityRefs: Some(AuthzEntityRefList{Values: []AuthzEntityRef{deploymentRef(7), {}}})}
		}), nil, []string{".6|1.2.1.1#1", ".6|1.2.1.1#2", ".6|1.2.3.2#0", ".6|1.2.4.1#1.1"}},
		{"an allow of the access kind", grant(func(g *AuthzGrant) {
			g.Grant.Value.Rule.Selector.EntityTypes = AuthzEntityTypeSelector{ExactEntityTypes: Some(AuthzEntityKindList{Values: []AuthzEntityKind{access}})}
		}), nil, nil},
		{"a deny that names the access kind", grant(func(g *AuthzGrant) {
			g.Grant.Value.Rule.Effect = denyEffect()
			g.Grant.Value.Rule.Selector.EntityTypes = AuthzEntityTypeSelector{ExactEntityTypes: Some(AuthzEntityKindList{Values: []AuthzEntityKind{access}})}
		}), []string{"core.value.AuthzRule@C3.1"}, nil},
		{"a deny of every kind", grant(func(g *AuthzGrant) { g.Grant.Value.Rule.Effect = denyEffect() }), []string{"core.value.AuthzRule@C3.1"}, nil},
		{"a deny of every kind but the access kind", grant(func(g *AuthzGrant) {
			g.Grant.Value.Rule.Effect = denyEffect()
			g.Grant.Value.Rule.Selector.EntityTypes = AuthzEntityTypeSelector{AllEntityTypesExcluding: Some(AuthzEntityKindList{Values: []AuthzEntityKind{access}})}
		}), nil, nil},
		{"a binding with no argument id and no values", bound(func(g *AuthzTemplateGrant) { g.Args[0] = AuthzArgumentBinding{} }),
			[]string{"core.value.PositiveU32@S2.1"}, []string{".6|2.2#0.2"}},
		{"bindings of empty values", bound(func(g *AuthzTemplateGrant) {
			g.Args = []AuthzArgumentBinding{
				{ArgumentID: 1, Values: AuthzArgumentValues{Value: AuthzArgumentValuesValueOneof{Permissions: &AuthzPermissionValues{}}}},
				{ArgumentID: 2, Values: AuthzArgumentValues{Value: AuthzArgumentValuesValueOneof{Spaces: &AuthzSpaceValues{}}}},
				{ArgumentID: 3, Values: AuthzArgumentValues{Value: AuthzArgumentValuesValueOneof{EntityTypes: &AuthzEntityValues{}}}},
				{ArgumentID: 4, Values: AuthzArgumentValues{Value: AuthzArgumentValuesValueOneof{EntityRefs: &AuthzReferenceValues{}}}},
			}
		}), []string{"core.value.AuthzEntityValues@C11.1", "core.value.AuthzPermissionValues@C9.1",
			"core.value.AuthzReferenceValues@C12.1", "core.value.AuthzSpaceValues@C10.1"}, nil},
		{"a bound verb that is no case", bound(func(g *AuthzTemplateGrant) { g.Args[1].Values.Value.Permissions.Values = []AuthzVerb{0} }),
			nil, []string{".6|2.2#1.2|1.1#0"}},
	})
	c := grant(func(g *AuthzGrant) { g.Users.ExactUsers = Some(UserIdList{Values: []uint64{1, 2, 1}}) }).CheckValue()
	if got := pathsOf(c.Laws, LawAuthzUserSelectorUsersDistinct); !slices.Equal(got, []string{".5.1#2"}) {
		t.Errorf("the path of the user listed twice = %v", got)
	}
	c = grant(func(g *AuthzGrant) { g.Grant.Value.Rule.Effect = denyEffect() }).CheckValue()
	if got := pathsOf(c.Laws, LawAuthzRuleCannotDenyAccess); !slices.Equal(got, []string{".6|1.2.3"}) {
		t.Errorf("the path of the deny = %v", got)
	}
}

func TestValueLawsOfAGrantTemplate(t *testing.T) {
	tmpl := func(change func(t *AuthzGrantTemplate)) *CoreEntity {
		v := template()
		change(v)
		return entity(CoreEntityValueOneof{AuthzGrantTemplate: v})
	}
	spaceArg := AuthzTemplateArgument{ID: 1, Name: "space", Kind: AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE}
	runAccessCases(t, []accessCase{
		{"a name with a hyphen", tmpl(func(t *AuthzGrantTemplate) { t.Name = "space-admin" }), []string{"core.value.Identifier@S12.2"}, nil},
		{"no rules", tmpl(func(t *AuthzGrantTemplate) { t.Spec.Rules = nil }),
			[]string{"core.value.AuthzGrantTemplateSpec@C15.4", "core.value.AuthzGrantTemplateSpec@C15.5"}, nil},
		{"an argument twice", tmpl(func(t *AuthzGrantTemplate) { t.Spec.Arguments = []AuthzTemplateArgument{spaceArg, spaceArg} }),
			[]string{"core.value.AuthzGrantTemplateSpec@C15.1", "core.value.AuthzGrantTemplateSpec@C15.2"}, nil},
		{"an argument with id 0, a bad name and no kind", tmpl(func(t *AuthzGrantTemplate) {
			t.Spec.Arguments = append(t.Spec.Arguments, AuthzTemplateArgument{Name: "Other"})
		}), []string{"core.value.AuthzGrantTemplateSpec@C15.4", "core.value.Identifier@S12.2", "core.value.PositiveU32@S2.1"}, []string{".4.1#1.3"}},
		{"an argument no rule uses", tmpl(func(t *AuthzGrantTemplate) {
			t.Spec.Arguments = append(t.Spec.Arguments, AuthzTemplateArgument{ID: 2, Name: "verbs", Kind: AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION})
		}), []string{"core.value.AuthzGrantTemplateSpec@C15.4"}, nil},
		{"an argument that is not declared", tmpl(func(t *AuthzGrantTemplate) { t.Spec.Rules[0].Selector.Spaces.Value.Argument.ArgumentID = 9 }),
			[]string{"core.value.AuthzGrantTemplateSpec@C15.3", "core.value.AuthzGrantTemplateSpec@C15.4"}, nil},
		{"an argument of another kind", tmpl(func(t *AuthzGrantTemplate) {
			t.Spec.Arguments[0].Kind = AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION
		}),
			[]string{"core.value.AuthzGrantTemplateSpec@C15.3"}, nil},
		{"a rule with no effect and no selectors", tmpl(func(t *AuthzGrantTemplate) {
			t.Spec.Arguments = nil
			t.Spec.Rules[0] = AuthzTemplateRule{}
		}), nil, []string{".4.2#0.1", ".4.2#0.2.1", ".4.2#0.2.2", ".4.2#0.2.3", ".4.2#0.2.4"}},
		{"a deny of every kind", tmpl(func(t *AuthzGrantTemplate) { t.Spec.Rules[0].Effect = denyEffect() }),
			[]string{"core.value.AuthzTemplateRule@C4.1"}, nil},
		{"a deny whose kinds are an argument", tmpl(func(t *AuthzGrantTemplate) {
			t.Spec.Arguments = append(t.Spec.Arguments, AuthzTemplateArgument{ID: 2, Name: "kinds", Kind: AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_TYPE})
			t.Spec.Rules[0].Effect = denyEffect()
			t.Spec.Rules[0].Selector.EntityTypes = AuthzTemplateEntityTypeSelector{Value: AuthzTemplateEntityTypeSelectorValueOneof{Argument: &AuthzArgument{ArgumentID: 2}}}
		}), nil, nil},
		{"a selector that states both lists", tmpl(func(t *AuthzGrantTemplate) {
			t.Spec.Rules[0].Selector.Permissions.Value.Selector.ExactVerbs = Some(AuthzVerbList{Values: []AuthzVerb{AuthzVerb_AUTHZ_VERB_VIEW}})
		}), []string{"core.value.AuthzPermissionSelector@C5.1"}, nil},
	})
	c := tmpl(func(t *AuthzGrantTemplate) { t.Spec.Rules[0].Selector.Spaces.Value.Argument.ArgumentID = 9 }).CheckValue()
	if got := pathsOf(c.Laws, LawAuthzGrantTemplateSpecArgumentsDeclared); !slices.Equal(got, []string{".4.2#0.2.2|1"}) {
		t.Errorf("the path of the argument that is not declared = %v", got)
	}
	if got := pathsOf(c.Laws, LawAuthzGrantTemplateSpecArgumentsUsed); !slices.Equal(got, []string{".4.1#0"}) {
		t.Errorf("the path of the argument that is not used = %v", got)
	}
}

func TestValueLawsOfANetworkPolicy(t *testing.T) {
	policy := func(change func(p *NetworkPolicy)) *CoreEntity {
		p := networkPolicy()
		change(p)
		return entity(CoreEntityValueOneof{NetworkPolicy: p})
	}
	runAccessCases(t, []accessCase{
		{"no ports", policy(func(p *NetworkPolicy) { p.Ports = nil }), nil, nil},
		{"one port", policy(func(p *NetworkPolicy) { p.Ports[0].Range = PortRange{Start: 443, End: 443} }), nil, nil},
		{"no action, no peers and no protocol", policy(func(p *NetworkPolicy) {
			*p = NetworkPolicy{Ports: []NetPortMatch{{Range: PortRange{Start: 1, End: 1}}}}
		}), nil, []string{".2", ".3.1", ".4.1", ".5#0.1"}},
		{"a range that ends before it starts", policy(func(p *NetworkPolicy) { p.Ports[0].Range = PortRange{Start: 90, End: 80} }),
			[]string{"core.value.PortRange@C25.1"}, nil},
		{"a range that ends at 0", policy(func(p *NetworkPolicy) { p.Ports[0].Range.End = 0 }),
			[]string{"core.value.Port@S1.1", "core.value.PortRange@C25.1"}, nil},
		{"a port above 65535", policy(func(p *NetworkPolicy) { p.Ports[0].Range.End = 65536 }), []string{"core.value.Port@S1.1"}, nil},
	})
	c := policy(func(p *NetworkPolicy) { p.Ports[0].Range.End = 65536 }).CheckValue()
	if got := pathsOf(c.Laws, LawPortInRange); !slices.Equal(got, []string{".5#0.2.2"}) {
		t.Errorf("the path of the port = %v", got)
	}
}

func TestValueLawsOfASpaceDomainPolicy(t *testing.T) {
	policy := func(change func(p *SpaceDomainPolicy)) *CoreEntity {
		p := domainPolicy()
		change(p)
		return entity(CoreEntityValueOneof{SpaceDomainPolicy: p})
	}
	domains := func(v ...string) func(p *SpaceDomainPolicy) {
		return func(p *SpaceDomainPolicy) { p.Rule.Selector.Domains.ExactDomains = Some(DomainList{Values: v}) }
	}
	many := make([]uint64, 257)
	for i := range many {
		many[i] = uint64(i)
	}
	runAccessCases(t, []accessCase{
		{"a name of 64 two-byte characters", policy(func(p *SpaceDomainPolicy) { p.Name = strings.Repeat("é", 64) }), nil, nil},
		{"a name of 65 characters with a trailing space", policy(func(p *SpaceDomainPolicy) { p.Name = strings.Repeat("a", 64) + " " }),
			[]string{"core.value.Name@S6.2", "core.value.Name@S6.3"}, nil},
		{"no name and no effect", policy(func(p *SpaceDomainPolicy) { p.Name, p.Rule.Effect = "", SpaceDomainEffect{} }),
			[]string{"core.value.Name@S6.1"}, []string{".4.1"}},
		{"no selectors", policy(func(p *SpaceDomainPolicy) { p.Rule.Selector = SpaceDomainSelector{} }),
			[]string{"core.value.AuthzSpaceSelector@C6.1", "core.value.DomainSelector@C31.1"}, nil},
		{"empty exact lists", policy(func(p *SpaceDomainPolicy) {
			p.Rule.Selector.Spaces.ExactSpaces = Some(SpaceIdList{})
			p.Rule.Selector.Domains.ExactDomains = Some(DomainList{})
		}), []string{"core.value.AuthzSpaceSelector@C6.2", "core.value.DomainSelector@C31.2"}, nil},
		{"spaces out of order", policy(func(p *SpaceDomainPolicy) {
			p.Rule.Selector.Spaces.ExactSpaces = Some(SpaceIdList{Values: []uint64{2, 1}})
		}),
			[]string{"core.value.SpaceDomainSelector@C53.2"}, nil},
		{"a space twice", policy(func(p *SpaceDomainPolicy) {
			p.Rule.Selector.Spaces.ExactSpaces = Some(SpaceIdList{Values: []uint64{1, 1}})
		}),
			[]string{"core.value.SpaceDomainSelector@C53.2"}, nil},
		{"257 spaces", policy(func(p *SpaceDomainPolicy) { p.Rule.Selector.Spaces.ExactSpaces = Some(SpaceIdList{Values: many}) }),
			[]string{"core.value.SpaceDomainSelector@C53.1"}, nil},
		{"domains out of order", policy(domains("example.com", "*.example.com")), []string{"core.value.DomainSelector@C31.4"}, nil},
		{"a domain in upper case", policy(domains("Example.com")), []string{"core.value.DomainPattern@S17.1"}, nil},
		{"a domain with a trailing dot", policy(domains("example.com.")), []string{"core.value.DomainPattern@S17.1"}, nil},
		{"a wildcard of nothing", policy(domains("*.")), []string{"core.value.DomainPattern@S17.1"}, nil},
		{"a wildcard inside a name", policy(domains("a.*.example.com")), []string{"core.value.DomainPattern@S17.1"}, nil},
		{"a label of 64 characters", policy(domains(strings.Repeat("a", 64) + ".com")), []string{"core.value.DomainPattern@S17.1"}, nil},
		{"every domain but one", policy(func(p *SpaceDomainPolicy) {
			p.Rule.Selector.Domains = DomainSelector{AllDomainsExcluding: Some(DomainList{Values: []string{"internal.example.com"}})}
		}), nil, nil},
	})
	c := policy(domains("example.com", "Example.org")).CheckValue()
	if got := pathsOf(c.Laws, LawDomainPatternHostnameOrWildcard); !slices.Equal(got, []string{".4.2.2.1#1"}) {
		t.Errorf("the path of the domain = %v", got)
	}
}

func TestValueLawsOfANodeAccessPolicy(t *testing.T) {
	policy := func(change func(p *NodeAccessPolicy)) *CoreEntity {
		p := nodePolicy()
		change(p)
		return entity(CoreEntityValueOneof{NodeAccessPolicy: p})
	}
	run := NodePermission_NODE_PERMISSION_RUN_DEPLOYMENTS
	runAccessCases(t, []accessCase{
		{"the default built-in, disabled", policy(func(p *NodeAccessPolicy) {
			p.Builtin, p.Disabled = NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT, true
		}), nil, nil},
		{"a built-in that is no case, and no effect", policy(func(p *NodeAccessPolicy) { p.Builtin, p.Rule.Effect = 3, NodeAccessEffect{} }),
			nil, []string{".4", ".6.1"}},
		{"a name with a leading space", policy(func(p *NodeAccessPolicy) { p.Name = " workers" }), []string{"core.value.Name@S6.3"}, nil},
		{"no selectors", policy(func(p *NodeAccessPolicy) { p.Nodes, p.Rule.Selector = NodeSelector{}, NodeAccessSelector{} }),
			[]string{"core.value.AuthzSpaceSelector@C6.1", "core.value.NodePermissionSelector@C27.1", "core.value.NodeSelector@C26.1"}, nil},
		{"empty exact lists", policy(func(p *NodeAccessPolicy) {
			p.Nodes = NodeSelector{ExactNodes: Some(NodeIdList{})}
			p.Rule.Selector.Permissions = NodePermissionSelector{ExactPermissions: Some(NodePermissionList{})}
			p.Rule.Selector.Spaces = AuthzSpaceSelector{ExactSpaces: Some(SpaceIdList{})}
		}), []string{"core.value.AuthzSpaceSelector@C6.2", "core.value.NodePermissionSelector@C27.2", "core.value.NodeSelector@C26.2"}, nil},
		{"lists out of order", policy(func(p *NodeAccessPolicy) {
			p.Nodes = NodeSelector{AllNodesExcluding: Some(NodeIdList{Values: []uint64{3, 2}})}
			p.Rule.Selector.Permissions = NodePermissionSelector{ExactPermissions: Some(NodePermissionList{Values: []NodePermission{run, run}})}
			p.Rule.Selector.Spaces = AuthzSpaceSelector{ExactSpaces: Some(SpaceIdList{Values: []uint64{5, 5}})}
		}), []string{"core.value.NodeAccessSelector@C52.2", "core.value.NodePermissionSelector@C27.4", "core.value.NodeSelector@C26.4"}, nil},
		{"257 nodes", policy(func(p *NodeAccessPolicy) {
			ids := make([]uint64, 257)
			for i := range ids {
				ids[i] = uint64(i + 1)
			}
			p.Nodes = NodeSelector{ExactNodes: Some(NodeIdList{Values: ids})}
		}), []string{"core.value.NodeSelector@C26.3"}, nil},
		{"a permission that is no case", policy(func(p *NodeAccessPolicy) {
			p.Rule.Selector.Permissions = NodePermissionSelector{AllPermissionsExcluding: Some(NodePermissionList{Values: []NodePermission{2}})}
		}), nil, []string{".6.2.1.2#0"}},
	})
}

func TestValueLawsOfTheSystemConfig(t *testing.T) {
	config := func(change func(s *SystemConfig)) *CoreEntity {
		s := systemConfig()
		change(s)
		return entity(CoreEntityValueOneof{SystemConfig: s})
	}
	runAccessCases(t, []accessCase{
		{"an id of 2", config(func(s *SystemConfig) { s.ID = 2 }), []string{"core.value.SingletonId@S5.1"}, nil},
		{"a prefix of five bytes", config(func(s *SystemConfig) { s.NetworkUlaPrefix = s.NetworkUlaPrefix[:5] }), nil, []string{".4"}},
		{"a prefix that is not locally assigned", config(func(s *SystemConfig) { s.NetworkUlaPrefix[0] = 0xfc }), []string{"core.value.SystemConfig@R15.1"}, nil},
		{"a setting with no value", config(func(s *SystemConfig) { s.Settings.Backup.S3Bucket = StringSetting{} }), nil, []string{".2.5.4.1"}},
		{"settings that name versions", config(func(s *SystemConfig) {
			s.Settings.HttpWeb.Listen = StringSetting{Value: StringSettingValue{Value: StringSettingValueValueOneof{PlainValueRef: &PlainValueRef{PlainValueID: 4, Version: 2}}}}
			s.Settings.Repo.GithubToken = Some(SecretRef{SecretID: 9, Version: 1})
		}), nil, nil},
		{"settings that name version 0", config(func(s *SystemConfig) {
			s.Settings.Auth.RequirePasskey = BoolSetting{Value: BoolSettingValue{Value: BoolSettingValueValueOneof{PlainValueRef: &PlainValueRef{PlainValueID: 4}}}}
			s.Settings.LargeAssets.S3SecretAccessKey = Some(SecretRef{SecretID: 9})
		}), []string{"core.value.PositiveU32@S2.1"}, nil},
	})
	c := config(func(s *SystemConfig) {
		s.Settings.Auth.RequirePasskey = BoolSetting{Value: BoolSettingValue{Value: BoolSettingValueValueOneof{PlainValueRef: &PlainValueRef{PlainValueID: 4}}}}
		s.Settings.LargeAssets.S3SecretAccessKey = Some(SecretRef{SecretID: 9})
	}).CheckValue()
	if got := pathsOf(c.Laws, LawPositiveU32Positive); !slices.Equal(got, []string{".2.6.3.2", ".2.7.2.1|2.2"}) {
		t.Errorf("the paths of the versions = %v", got)
	}
}

func referencesOf(e *CoreEntity) []string {
	names := map[CoreEntityType]string{
		CoreEntityType_CORE_ENTITY_SPACE:                "space",
		CoreEntityType_CORE_ENTITY_DEPLOYMENT:           "deployment",
		CoreEntityType_CORE_ENTITY_NODE:                 "node",
		CoreEntityType_CORE_ENTITY_USER:                 "user",
		CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE: "template",
		CoreEntityType_CORE_ENTITY_SECRET:               "secret",
		CoreEntityType_CORE_ENTITY_PLAIN_VALUE:          "plain value",
	}
	var out []string
	for _, r := range e.References() {
		out = append(out, names[r.Type]+" "+strconv.FormatUint(r.ID, 10)+" "+r.Law.String()+" "+pathOf(r.At.Path()))
	}
	return out
}

func TestTheReferencesOfTheAccessTypes(t *testing.T) {
	spaces := func(ids ...uint64) AuthzSpaceSelector {
		return AuthzSpaceSelector{ExactSpaces: Some(SpaceIdList{Values: ids})}
	}
	rule := ruleGrant()
	rule.Users = AuthzUserSelector{AllUsersExcluding: Some(UserIdList{Values: []uint64{7}})}
	rule.Grant.Value.Rule.Selector.Spaces = spaces(3, 4)
	rule.Grant.Value.Rule.Selector.EntityRefs = AuthzEntityRefSelector{ExactEntityRefs: Some(AuthzEntityRefList{Values: []AuthzEntityRef{deploymentRef(9)}})}
	tmpl := template()
	tmpl.Spec.Rules = append(tmpl.Spec.Rules, tmpl.Spec.Rules[0])
	tmpl.Spec.Rules[1].Selector.Spaces = AuthzTemplateSpaceSelector{Value: AuthzTemplateSpaceSelectorValueOneof{Selector: &AuthzSpaceSelector{AllSpacesExcluding: Some(SpaceIdList{Values: []uint64{6}})}}}
	nodes := nodePolicy()
	nodes.Rule.Selector.Spaces = spaces(5)
	config := systemConfig()
	config.Settings.Backup.S3SecretAccessKey = Some(SecretRef{SecretID: 11, Version: 2})
	config.Settings.HttpsWeb.Listen = StringSetting{Value: StringSettingValue{Value: StringSettingValueValueOneof{PlainValueRef: &PlainValueRef{PlainValueID: 12, Version: 1}}}}
	config.Settings.Auth.RequirePasskey = BoolSetting{Value: BoolSettingValue{Value: BoolSettingValueValueOneof{PlainValueRef: &PlainValueRef{PlainValueID: 13, Version: 4}}}}
	for _, tc := range []struct {
		name   string
		entity *CoreEntity
		want   []string
	}{
		{"a grant of a rule", entity(CoreEntityValueOneof{AuthzGrant: rule}), []string{
			"user 7 core.global.AuthzUserSelector@C13.all_users_excluding@2.exists .5.2#0",
			"space 3 core.global.AuthzSpaceSelector@C6.exact_spaces@1.exists .6|1.2.2.1#0",
			"space 4 core.global.AuthzSpaceSelector@C6.exact_spaces@1.exists .6|1.2.2.1#1",
		}},
		{"a grant of a template", entity(CoreEntityValueOneof{AuthzGrant: templateGrant()}), []string{
			"user 1 core.global.AuthzUserSelector@C13.exact_users@1.exists .5.1#0",
			"user 2 core.global.AuthzUserSelector@C13.exact_users@1.exists .5.1#1",
			"template 3 core.global.AuthzTemplateGrant@C14.template_id@1.exists .6|2.1",
			"space 4 core.global.AuthzSpaceValues@C10.values@1.exists .6|2.2#0.2|2.1#0",
		}},
		{"a template", entity(CoreEntityValueOneof{AuthzGrantTemplate: tmpl}), []string{
			"space 6 core.global.AuthzSpaceSelector@C6.all_spaces_excluding@2.exists .4.2#1.2.2|2.2#0",
		}},
		{"a network policy", entity(CoreEntityValueOneof{NetworkPolicy: networkPolicy()}), []string{
			"space 2 core.global.SpacePeer@C23.space_id@1.exists .3.1|1.1",
			"deployment 5 core.global.DeploymentPeer@C24.deployment_id@1.exists .4.1|2.1",
		}},
		{"a domain policy", entity(CoreEntityValueOneof{SpaceDomainPolicy: domainPolicy()}), []string{
			"space 1 core.global.AuthzSpaceSelector@C6.exact_spaces@1.exists .4.2.1.1#0",
			"space 2 core.global.AuthzSpaceSelector@C6.exact_spaces@1.exists .4.2.1.1#1",
		}},
		{"a node access policy", entity(CoreEntityValueOneof{NodeAccessPolicy: nodes}), []string{
			"node 1 core.global.NodeSelector@C26.exact_nodes@1.exists .5.1#0",
			"node 2 core.global.NodeSelector@C26.exact_nodes@1.exists .5.1#1",
			"space 5 core.global.AuthzSpaceSelector@C6.exact_spaces@1.exists .6.2.2.1#0",
		}},
		{"references to nothing", entity(CoreEntityValueOneof{NodeAccessPolicy: &NodeAccessPolicy{
			Nodes: NodeSelector{AllNodesExcluding: Some(NodeIdList{Values: []uint64{0}})},
			Rule:  NodeAccessRule{Selector: NodeAccessSelector{Spaces: spaces(0, 70000)}},
		}}), []string{
			"node 0 core.global.NodeSelector@C26.all_nodes_excluding@2.exists .5.2#0",
			"space 0 core.global.AuthzSpaceSelector@C6.exact_spaces@1.exists .6.2.2.1#0",
			"space 70000 core.global.AuthzSpaceSelector@C6.exact_spaces@1.exists .6.2.2.1#1",
		}},
		{"peers that name nothing", entity(CoreEntityValueOneof{NetworkPolicy: &NetworkPolicy{
			Source:      NetworkPolicyPeer{Target: NetworkPolicyPeerTarget{Value: NetworkPolicyPeerTargetValueOneof{Deployment: &DeploymentPeer{}}}},
			Destination: NetworkPolicyPeer{Target: NetworkPolicyPeerTarget{Value: NetworkPolicyPeerTargetValueOneof{Space: &SpacePeer{SpaceID: 70000}}}},
		}}), []string{
			"deployment 0 core.global.DeploymentPeer@C24.deployment_id@1.exists .3.1|2.1",
			"space 70000 core.global.SpacePeer@C23.space_id@1.exists .4.1|1.1",
		}},
		{"the system config", entity(CoreEntityValueOneof{SystemConfig: config}), []string{
			"plain value 12 core.global.PlainValueRef@C35.plain_value_id@1.exists .2.2.2.1|2.1",
			"secret 11 core.global.SecretRef@C34.secret_id@1.exists .2.5.3.1",
			"plain value 13 core.global.PlainValueRef@C35.plain_value_id@1.exists .2.7.2.1|2.1",
		}},
	} {
		if got := referencesOf(tc.entity); !slices.Equal(got, tc.want) {
			t.Errorf("%s: references =\n\t%s\nwant\n\t%s", tc.name, strings.Join(got, "\n\t"), strings.Join(tc.want, "\n\t"))
		}
	}
}
