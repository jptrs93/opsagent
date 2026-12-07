package laws

import (
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// The value check of apigen against the checks a write runs today: Shape
// and the generated Validate. The two agree on every case below but the
// named ones, where the data model states another rule than the code held.

const (
	// A name of a policy is at most 64 characters, where the code counted
	// bytes.
	lengthsCountCharacters = "lengths count characters"
	// A deny that reaches the access kind through the list of exclusions is
	// refused, where the code read the exact list alone.
	denyThroughExclusions = "a deny of the access kind through all_entity_types_excluding"
	// An id that names no entity is refused by the check of the reference in
	// the operation, and no value law bounds it.
	boundOfAReference = "a bound that the check of a reference makes redundant"
	// A value law that the code checked on the change of the entity, or
	// never reached.
	builtinStaysEnabled = "a built-in stays enabled"
	// The first byte of the network prefix, which no write checked.
	locallyAssignedPrefix = "the network prefix is locally assigned"
)

type accessCheckCase struct {
	name      string
	entity    *apigen.CoreEntity
	exception string
}

func verbList(v ...apigen.AuthzVerb) apigen.Maybe[apigen.AuthzVerbList] {
	return apigen.Some(apigen.AuthzVerbList{Values: v})
}

func spaceList(v ...uint64) apigen.Maybe[apigen.SpaceIdList] {
	return apigen.Some(apigen.SpaceIdList{Values: v})
}

func kindList(v ...apigen.AuthzEntityKind) apigen.Maybe[apigen.AuthzEntityKindList] {
	return apigen.Some(apigen.AuthzEntityKindList{Values: v})
}

func refList(v ...apigen.AuthzEntityRef) apigen.Maybe[apigen.AuthzEntityRefList] {
	return apigen.Some(apigen.AuthzEntityRefList{Values: v})
}

func userList(v ...uint64) apigen.Maybe[apigen.UserIdList] {
	return apigen.Some(apigen.UserIdList{Values: v})
}

func domainList(v ...string) apigen.Maybe[apigen.DomainList] {
	return apigen.Some(apigen.DomainList{Values: v})
}

func nodeList(v ...uint64) apigen.Maybe[apigen.NodeIdList] {
	return apigen.Some(apigen.NodeIdList{Values: v})
}

func permissionList(v ...apigen.NodePermission) apigen.Maybe[apigen.NodePermissionList] {
	return apigen.Some(apigen.NodePermissionList{Values: v})
}

func deploymentTarget(id uint64) apigen.AuthzEntityRef {
	return apigen.AuthzEntityRef{Target: apigen.AuthzEntityRefTarget{Value: apigen.Some(apigen.AuthzEntityRefTargetValueOneof{Deployment: &id})}}
}

func allow() apigen.AuthzEffect {
	return apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Allow: &apigen.AuthzAllow{}}}
}

func deny() apigen.AuthzEffect {
	return apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Deny: &apigen.AuthzDeny{}}}
}

func baseGrant() *apigen.AuthzGrant {
	return &apigen.AuthzGrant{
		Name:  apigen.Some("admins"),
		Users: apigen.AuthzUserSelector{ExactUsers: userList(1, 2)},
		Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: &apigen.AuthzRule{Effect: allow(), Selector: apigen.AuthzSelector{
			Permissions: apigen.AuthzPermissionSelector{AllVerbsExcluding: verbList()},
			Spaces:      apigen.AuthzSpaceSelector{AllSpacesExcluding: spaceList()},
			EntityTypes: apigen.AuthzEntityTypeSelector{AllEntityTypesExcluding: kindList()},
			EntityRefs:  apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: refList()},
		}}}},
	}
}

func baseBoundGrant() *apigen.AuthzGrant {
	g := baseGrant()
	g.Grant = apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: 3, Args: []apigen.AuthzArgumentBinding{
		{ArgumentID: 1, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{Spaces: &apigen.AuthzSpaceValues{Values: []uint64{4}}}}},
		{ArgumentID: 2, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{Permissions: &apigen.AuthzPermissionValues{Values: []apigen.AuthzVerb{apigen.AuthzVerb_AUTHZ_VERB_VIEW}}}}},
		{ArgumentID: 3, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{EntityTypes: &apigen.AuthzEntityValues{Values: []apigen.AuthzEntityKind{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET}}}}},
		{ArgumentID: 4, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{EntityRefs: &apigen.AuthzReferenceValues{Values: []apigen.AuthzEntityRef{deploymentTarget(7)}}}}},
	}}}}
	return g
}

func baseTemplate() *apigen.AuthzGrantTemplate {
	return &apigen.AuthzGrantTemplate{Name: "space_admin", Spec: apigen.AuthzGrantTemplateSpec{
		Arguments: []apigen.AuthzTemplateArgument{{ID: 1, Name: "space", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE}},
		Rules: []apigen.AuthzTemplateRule{{Effect: allow(), Selector: apigen.AuthzTemplateSelector{
			Permissions: apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Selector: &apigen.AuthzPermissionSelector{AllVerbsExcluding: verbList()}}},
			Spaces:      apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 1}}},
			EntityTypes: apigen.AuthzTemplateEntityTypeSelector{Value: apigen.AuthzTemplateEntityTypeSelectorValueOneof{Selector: &apigen.AuthzEntityTypeSelector{AllEntityTypesExcluding: kindList()}}},
			EntityRefs:  apigen.AuthzTemplateEntityRefSelector{Value: apigen.AuthzTemplateEntityRefSelectorValueOneof{Selector: &apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: refList()}}},
		}}},
	}}
}

func baseNetworkPolicy() *apigen.NetworkPolicy {
	return &apigen.NetworkPolicy{
		Action:      apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW,
		Source:      apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Space: &apigen.SpacePeer{SpaceID: 2}}}},
		Destination: apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Deployment: &apigen.DeploymentPeer{DeploymentID: 5}}}},
		Ports:       []apigen.NetPortMatch{{Protocol: apigen.NetProtocol_NET_PROTOCOL_TCP, Range: apigen.PortRange{Start: 80, End: 90}}},
	}
}

func baseDomainPolicy() *apigen.SpaceDomainPolicy {
	return &apigen.SpaceDomainPolicy{Name: "public", Rule: apigen.SpaceDomainRule{
		Effect: apigen.SpaceDomainEffect{Value: apigen.SpaceDomainEffectValueOneof{Allow: &apigen.SpaceDomainAllow{}}},
		Selector: apigen.SpaceDomainSelector{
			Spaces:  apigen.AuthzSpaceSelector{ExactSpaces: spaceList(1, 2)},
			Domains: apigen.DomainSelector{ExactDomains: domainList("*.example.com", "example.com")},
		},
	}}
}

func baseNodePolicy() *apigen.NodeAccessPolicy {
	return &apigen.NodeAccessPolicy{Name: "workers",
		Nodes: apigen.NodeSelector{ExactNodes: nodeList(1, 2)},
		Rule: apigen.NodeAccessRule{
			Effect: apigen.NodeAccessEffect{Value: apigen.NodeAccessEffectValueOneof{Allow: &apigen.NodeAccessAllow{}}},
			Selector: apigen.NodeAccessSelector{
				Permissions: apigen.NodePermissionSelector{ExactPermissions: permissionList(apigen.NodePermission_NODE_PERMISSION_RUN_DEPLOYMENTS)},
				Spaces:      apigen.AuthzSpaceSelector{AllSpacesExcluding: spaceList()},
			},
		},
	}
}

func literal(s string) apigen.StringSetting {
	return apigen.StringSetting{Value: apigen.StringSettingValue{Value: apigen.StringSettingValueValueOneof{Literal: &s}}}
}

func flag(b bool) apigen.BoolSetting {
	return apigen.BoolSetting{Value: apigen.BoolSettingValue{Value: apigen.BoolSettingValueValueOneof{Literal: &b}}}
}

func baseSystemConfig() *apigen.SystemConfig {
	s, b := literal(""), flag(false)
	return &apigen.SystemConfig{ID: 1, NetworkUlaPrefix: []byte{0xfd, 1, 2, 3, 4, 5}, Settings: apigen.ClusterSettings{
		HttpWeb:     apigen.HttpWebSettings{Enabled: flag(true), Listen: literal(":8080")},
		HttpsWeb:    apigen.HttpsWebSettings{Enabled: b, Listen: s, TlsSelfManaged: b, AcmeHosts: s, AcmeEmail: s},
		Cluster:     apigen.ClusterListenSettings{Listen: s},
		Backup:      apigen.BackupSettings{Enabled: b, S3AccessKeyID: s, S3Bucket: s, S3Path: s, S3Region: s, S3Endpoint: s},
		LargeAssets: apigen.LargeAssetsSettings{UseSeparateS3: b, S3AccessKeyID: s, S3Bucket: s, S3Path: s, S3Region: s, S3Endpoint: s, KeepLocalCopy: b},
		Auth:        apigen.AuthSettings{PasswordLoginEnabled: b, RequirePasskey: b},
		Archive:     apigen.ArchiveSettings{Enabled: b, S3Path: s},
	}}
}

func accessCheckCases() []accessCheckCase {
	var out []accessCheckCase
	add := func(name, exception string, v apigen.CoreEntityValueOneof) {
		out = append(out, accessCheckCase{name: name, exception: exception, entity: &apigen.CoreEntity{Value: v}})
	}
	grant := func(name, exception string, change func(g *apigen.AuthzGrant)) {
		g := baseGrant()
		change(g)
		add("grant: "+name, exception, apigen.CoreEntityValueOneof{AuthzGrant: g})
	}
	rule := func(name, exception string, change func(r *apigen.AuthzRule)) {
		grant(name, exception, func(g *apigen.AuthzGrant) { change(g.Grant.Value.Rule) })
	}
	bound := func(name, exception string, change func(g *apigen.AuthzTemplateGrant)) {
		g := baseBoundGrant()
		change(g.Grant.Value.Template)
		add("bound grant: "+name, exception, apigen.CoreEntityValueOneof{AuthzGrant: g})
	}
	template := func(name, exception string, change func(t *apigen.AuthzGrantTemplate)) {
		t := baseTemplate()
		change(t)
		add("template: "+name, exception, apigen.CoreEntityValueOneof{AuthzGrantTemplate: t})
	}
	network := func(name, exception string, change func(p *apigen.NetworkPolicy)) {
		p := baseNetworkPolicy()
		change(p)
		add("network policy: "+name, exception, apigen.CoreEntityValueOneof{NetworkPolicy: p})
	}
	domain := func(name, exception string, change func(p *apigen.SpaceDomainPolicy)) {
		p := baseDomainPolicy()
		change(p)
		add("domain policy: "+name, exception, apigen.CoreEntityValueOneof{SpaceDomainPolicy: p})
	}
	node := func(name, exception string, change func(p *apigen.NodeAccessPolicy)) {
		p := baseNodePolicy()
		change(p)
		add("node access policy: "+name, exception, apigen.CoreEntityValueOneof{NodeAccessPolicy: p})
	}
	config := func(name, exception string, change func(s *apigen.SystemConfig)) {
		s := baseSystemConfig()
		change(s)
		add("system config: "+name, exception, apigen.CoreEntityValueOneof{SystemConfig: s})
	}
	access := apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
	view := apigen.AuthzVerb_AUTHZ_VERB_VIEW
	run := apigen.NodePermission_NODE_PERMISSION_RUN_DEPLOYMENTS

	grant("as it is", "", func(g *apigen.AuthzGrant) {})
	grant("no name", "", func(g *apigen.AuthzGrant) { g.Name = apigen.Maybe[string]{} })
	grant("an empty name", "", func(g *apigen.AuthzGrant) { g.Name = apigen.Some("") })
	grant("a name of 64", "", func(g *apigen.AuthzGrant) { g.Name = apigen.Some(strings.Repeat("a", 64)) })
	grant("a name of 65", "", func(g *apigen.AuthzGrant) { g.Name = apigen.Some(strings.Repeat("a", 65)) })
	grant("a name in upper case", "", func(g *apigen.AuthzGrant) { g.Name = apigen.Some("Admins") })
	grant("a name that starts with a digit", "", func(g *apigen.AuthzGrant) { g.Name = apigen.Some("1admins") })
	grant("a name with a space", "", func(g *apigen.AuthzGrant) { g.Name = apigen.Some("admins ") })
	grant("a name with an accent", "", func(g *apigen.AuthzGrant) { g.Name = apigen.Some("café") })
	grant("a built-in that is no case", "", func(g *apigen.AuthzGrant) { g.Builtin = 2 })
	grant("a built-in", "", func(g *apigen.AuthzGrant) { g.Builtin = apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY })
	grant("a built-in that is disabled", builtinStaysEnabled, func(g *apigen.AuthzGrant) {
		g.Builtin, g.Disabled = apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY, true
	})
	grant("disabled", "", func(g *apigen.AuthzGrant) { g.Disabled = true })
	grant("both user lists", "", func(g *apigen.AuthzGrant) { g.Users.AllUsersExcluding = userList() })
	grant("no user list", "", func(g *apigen.AuthzGrant) { g.Users = apigen.AuthzUserSelector{} })
	grant("an empty exact user list", "", func(g *apigen.AuthzGrant) { g.Users.ExactUsers = userList() })
	grant("every user", "", func(g *apigen.AuthzGrant) { g.Users = apigen.AuthzUserSelector{AllUsersExcluding: userList()} })
	grant("every user but two", "", func(g *apigen.AuthzGrant) { g.Users = apigen.AuthzUserSelector{AllUsersExcluding: userList(9, 3)} })
	grant("a user twice", "", func(g *apigen.AuthzGrant) { g.Users.ExactUsers = userList(1, 2, 1) })
	grant("an excluded user twice", "", func(g *apigen.AuthzGrant) { g.Users = apigen.AuthzUserSelector{AllUsersExcluding: userList(4, 4)} })
	grant("user 0", boundOfAReference, func(g *apigen.AuthzGrant) { g.Users.ExactUsers = userList(0, 1) })
	grant("no source", "", func(g *apigen.AuthzGrant) { g.Grant = apigen.AuthzGrantSource{} })
	rule("no effect", "", func(r *apigen.AuthzRule) { r.Effect = apigen.AuthzEffect{} })
	rule("no selectors", "", func(r *apigen.AuthzRule) { r.Selector = apigen.AuthzSelector{} })
	rule("no permission list", "", func(r *apigen.AuthzRule) { r.Selector.Permissions = apigen.AuthzPermissionSelector{} })
	rule("both permission lists", "", func(r *apigen.AuthzRule) { r.Selector.Permissions.ExactVerbs = verbList(view) })
	rule("an empty exact permission list", "", func(r *apigen.AuthzRule) {
		r.Selector.Permissions = apigen.AuthzPermissionSelector{ExactVerbs: verbList()}
	})
	rule("exact permissions", "", func(r *apigen.AuthzRule) {
		r.Selector.Permissions = apigen.AuthzPermissionSelector{ExactVerbs: verbList(view, apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS, view)}
	})
	rule("verb 0", "", func(r *apigen.AuthzRule) {
		r.Selector.Permissions = apigen.AuthzPermissionSelector{ExactVerbs: verbList(0)}
	})
	rule("verb 10 excluded", "", func(r *apigen.AuthzRule) { r.Selector.Permissions.AllVerbsExcluding = verbList(10) })
	rule("no space list", "", func(r *apigen.AuthzRule) { r.Selector.Spaces = apigen.AuthzSpaceSelector{} })
	rule("both space lists", "", func(r *apigen.AuthzRule) { r.Selector.Spaces.ExactSpaces = spaceList(1) })
	rule("an empty exact space list", "", func(r *apigen.AuthzRule) { r.Selector.Spaces = apigen.AuthzSpaceSelector{ExactSpaces: spaceList()} })
	rule("exact spaces out of order", "", func(r *apigen.AuthzRule) {
		r.Selector.Spaces = apigen.AuthzSpaceSelector{ExactSpaces: spaceList(3, 0, 3)}
	})
	rule("space 65536", boundOfAReference, func(r *apigen.AuthzRule) {
		r.Selector.Spaces = apigen.AuthzSpaceSelector{ExactSpaces: spaceList(65536)}
	})
	rule("space 65536 excluded", boundOfAReference, func(r *apigen.AuthzRule) { r.Selector.Spaces.AllSpacesExcluding = spaceList(65536) })
	rule("no kind list", "", func(r *apigen.AuthzRule) { r.Selector.EntityTypes = apigen.AuthzEntityTypeSelector{} })
	rule("both kind lists", "", func(r *apigen.AuthzRule) { r.Selector.EntityTypes.ExactEntityTypes = kindList(access) })
	rule("an empty exact kind list", "", func(r *apigen.AuthzRule) {
		r.Selector.EntityTypes = apigen.AuthzEntityTypeSelector{ExactEntityTypes: kindList()}
	})
	rule("kind 0", "", func(r *apigen.AuthzRule) {
		r.Selector.EntityTypes = apigen.AuthzEntityTypeSelector{ExactEntityTypes: kindList(0)}
	})
	rule("kind 11 excluded", "", func(r *apigen.AuthzRule) { r.Selector.EntityTypes.AllEntityTypesExcluding = kindList(11) })
	rule("an allow of the access kind", "", func(r *apigen.AuthzRule) {
		r.Selector.EntityTypes = apigen.AuthzEntityTypeSelector{ExactEntityTypes: kindList(access)}
	})
	rule("a deny that names the access kind", "", func(r *apigen.AuthzRule) {
		r.Effect = deny()
		r.Selector.EntityTypes = apigen.AuthzEntityTypeSelector{ExactEntityTypes: kindList(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, access)}
	})
	rule("a deny of secrets", "", func(r *apigen.AuthzRule) {
		r.Effect = deny()
		r.Selector.EntityTypes = apigen.AuthzEntityTypeSelector{ExactEntityTypes: kindList(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET)}
	})
	rule("a deny of every kind", denyThroughExclusions, func(r *apigen.AuthzRule) { r.Effect = deny() })
	rule("a deny of every kind but secrets", denyThroughExclusions, func(r *apigen.AuthzRule) {
		r.Effect = deny()
		r.Selector.EntityTypes.AllEntityTypesExcluding = kindList(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET)
	})
	rule("a deny of every kind but the access kind", "", func(r *apigen.AuthzRule) {
		r.Effect = deny()
		r.Selector.EntityTypes.AllEntityTypesExcluding = kindList(access)
	})
	rule("no ref list", "", func(r *apigen.AuthzRule) { r.Selector.EntityRefs = apigen.AuthzEntityRefSelector{} })
	rule("both ref lists", "", func(r *apigen.AuthzRule) { r.Selector.EntityRefs.ExactEntityRefs = refList(deploymentTarget(1)) })
	rule("an empty exact ref list", "", func(r *apigen.AuthzRule) {
		r.Selector.EntityRefs = apigen.AuthzEntityRefSelector{ExactEntityRefs: refList()}
	})
	rule("exact refs", "", func(r *apigen.AuthzRule) {
		r.Selector.EntityRefs = apigen.AuthzEntityRefSelector{ExactEntityRefs: refList(deploymentTarget(7), deploymentTarget(7))}
	})
	rule("a ref with no target", "", func(r *apigen.AuthzRule) {
		r.Selector.EntityRefs.AllEntityRefsExcluding = refList(apigen.AuthzEntityRef{})
	})
	rule("a ref to deployment 0", boundOfAReference, func(r *apigen.AuthzRule) { r.Selector.EntityRefs.AllEntityRefsExcluding = refList(deploymentTarget(0)) })

	bound("as it is", "", func(g *apigen.AuthzTemplateGrant) {})
	bound("no bindings", "", func(g *apigen.AuthzTemplateGrant) { g.Args = nil })
	bound("template 0", "", func(g *apigen.AuthzTemplateGrant) { g.TemplateID = 0 })
	bound("argument 0", "", func(g *apigen.AuthzTemplateGrant) { g.Args[0].ArgumentID = 0 })
	bound("an argument bound twice", "", func(g *apigen.AuthzTemplateGrant) { g.Args[1].ArgumentID = 1 })
	bound("no values", "", func(g *apigen.AuthzTemplateGrant) { g.Args[0].Values = apigen.AuthzArgumentValues{} })
	bound("no spaces", "", func(g *apigen.AuthzTemplateGrant) { g.Args[0].Values.Value.Spaces.Values = nil })
	bound("no verbs", "", func(g *apigen.AuthzTemplateGrant) { g.Args[1].Values.Value.Permissions.Values = nil })
	bound("no kinds", "", func(g *apigen.AuthzTemplateGrant) { g.Args[2].Values.Value.EntityTypes.Values = nil })
	bound("no refs", "", func(g *apigen.AuthzTemplateGrant) { g.Args[3].Values.Value.EntityRefs.Values = nil })
	bound("verb 0", "", func(g *apigen.AuthzTemplateGrant) {
		g.Args[1].Values.Value.Permissions.Values = []apigen.AuthzVerb{view, 0}
	})
	bound("kind 11", "", func(g *apigen.AuthzTemplateGrant) {
		g.Args[2].Values.Value.EntityTypes.Values = []apigen.AuthzEntityKind{11}
	})
	bound("the access kind", "", func(g *apigen.AuthzTemplateGrant) {
		g.Args[2].Values.Value.EntityTypes.Values = []apigen.AuthzEntityKind{access}
	})

	template("as it is", "", func(t *apigen.AuthzGrantTemplate) {})
	template("no name", "", func(t *apigen.AuthzGrantTemplate) { t.Name = "" })
	template("a name with a hyphen", "", func(t *apigen.AuthzGrantTemplate) { t.Name = "space-admin" })
	template("a name of 65", "", func(t *apigen.AuthzGrantTemplate) { t.Name = strings.Repeat("a", 65) })
	template("a built-in", "", func(t *apigen.AuthzGrantTemplate) { t.Builtin = true })
	template("no rules", "", func(t *apigen.AuthzGrantTemplate) { t.Spec = apigen.AuthzGrantTemplateSpec{} })
	template("no arguments", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Arguments = nil
		t.Spec.Rules[0].Selector.Spaces = apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Selector: &apigen.AuthzSpaceSelector{ExactSpaces: spaceList(1)}}}
	})
	template("an argument that is not declared", "", func(t *apigen.AuthzGrantTemplate) { t.Spec.Arguments = nil })
	template("an argument of another kind", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Arguments[0].Kind = apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION
	})
	template("an argument no rule uses", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Arguments = append(t.Spec.Arguments, apigen.AuthzTemplateArgument{ID: 2, Name: "verbs", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION})
	})
	template("an argument id twice", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Arguments = append(t.Spec.Arguments, apigen.AuthzTemplateArgument{ID: 1, Name: "other", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE})
	})
	template("an argument name twice", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Arguments = append(t.Spec.Arguments, apigen.AuthzTemplateArgument{ID: 2, Name: "space", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION})
		t.Spec.Rules[0].Selector.Permissions = apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 2}}}
	})
	template("every position an argument", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Arguments = []apigen.AuthzTemplateArgument{
			{ID: 1, Name: "space", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE},
			{ID: 2, Name: "verbs", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION},
			{ID: 3, Name: "kinds", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_TYPE},
			{ID: 4, Name: "refs", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_ENTITY_REF},
		}
		t.Spec.Rules[0].Effect = deny()
		t.Spec.Rules[0].Selector = apigen.AuthzTemplateSelector{
			Permissions: apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 2}}},
			Spaces:      apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 1}}},
			EntityTypes: apigen.AuthzTemplateEntityTypeSelector{Value: apigen.AuthzTemplateEntityTypeSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 3}}},
			EntityRefs:  apigen.AuthzTemplateEntityRefSelector{Value: apigen.AuthzTemplateEntityRefSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 4}}},
		}
	})
	template("argument id 0", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Arguments[0].ID = 0
		t.Spec.Rules[0].Selector.Spaces.Value.Argument.ArgumentID = 0
	})
	template("an argument name in upper case", "", func(t *apigen.AuthzGrantTemplate) { t.Spec.Arguments[0].Name = "Space" })
	template("an argument kind that is no case", "", func(t *apigen.AuthzGrantTemplate) { t.Spec.Arguments[0].Kind = 5 })
	template("a rule with no effect", "", func(t *apigen.AuthzGrantTemplate) { t.Spec.Rules[0].Effect = apigen.AuthzEffect{} })
	template("a rule with no permissions", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Rules[0].Selector.Permissions = apigen.AuthzTemplatePermissionSelector{}
	})
	template("a rule with no refs", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Rules[0].Selector.EntityRefs = apigen.AuthzTemplateEntityRefSelector{}
	})
	template("a selector with both lists", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Rules[0].Selector.Permissions.Value.Selector.ExactVerbs = verbList(view)
	})
	template("a selector with verb 0", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Rules[0].Selector.Permissions.Value.Selector.AllVerbsExcluding = verbList(0)
	})
	template("a deny that names the access kind", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Rules[0].Effect = deny()
		t.Spec.Rules[0].Selector.EntityTypes.Value.Selector = &apigen.AuthzEntityTypeSelector{ExactEntityTypes: kindList(access)}
	})
	template("a deny of every kind", denyThroughExclusions, func(t *apigen.AuthzGrantTemplate) { t.Spec.Rules[0].Effect = deny() })
	template("a deny of every kind but the access kind", "", func(t *apigen.AuthzGrantTemplate) {
		t.Spec.Rules[0].Effect = deny()
		t.Spec.Rules[0].Selector.EntityTypes.Value.Selector.AllEntityTypesExcluding = kindList(access)
	})

	network("as it is", "", func(p *apigen.NetworkPolicy) {})
	network("no ports", "", func(p *apigen.NetworkPolicy) { p.Ports = nil })
	network("no action", "", func(p *apigen.NetworkPolicy) { p.Action = 0 })
	network("an action that is no case", "", func(p *apigen.NetworkPolicy) { p.Action = 2 })
	network("no source", "", func(p *apigen.NetworkPolicy) { p.Source = apigen.NetworkPolicyPeer{} })
	network("no destination", "", func(p *apigen.NetworkPolicy) { p.Destination = apigen.NetworkPolicyPeer{} })
	network("space 65536", boundOfAReference, func(p *apigen.NetworkPolicy) { p.Source.Target.Value.Space.SpaceID = 65536 })
	network("deployment 0", boundOfAReference, func(p *apigen.NetworkPolicy) { p.Destination.Target.Value.Deployment.DeploymentID = 0 })
	network("a deployment of 25 bits", boundOfAReference, func(p *apigen.NetworkPolicy) { p.Destination.Target.Value.Deployment.DeploymentID = 1 << 24 })
	network("no protocol", "", func(p *apigen.NetworkPolicy) { p.Ports[0].Protocol = 0 })
	network("a protocol that is no case", "", func(p *apigen.NetworkPolicy) { p.Ports[0].Protocol = 3 })
	network("udp, one port", "", func(p *apigen.NetworkPolicy) {
		p.Ports[0] = apigen.NetPortMatch{Protocol: apigen.NetProtocol_NET_PROTOCOL_UDP, Range: apigen.PortRange{Start: 53, End: 53}}
	})
	network("a range that starts at 0", "", func(p *apigen.NetworkPolicy) { p.Ports[0].Range.Start = 0 })
	network("a range that ends at 0", "", func(p *apigen.NetworkPolicy) { p.Ports[0].Range.End = 0 })
	network("a range that ends before it starts", "", func(p *apigen.NetworkPolicy) { p.Ports[0].Range = apigen.PortRange{Start: 90, End: 80} })
	network("a range that ends at 65536", "", func(p *apigen.NetworkPolicy) { p.Ports[0].Range.End = 65536 })
	network("every port", "", func(p *apigen.NetworkPolicy) { p.Ports[0].Range = apigen.PortRange{Start: 1, End: 65535} })

	domain("as it is", "", func(p *apigen.SpaceDomainPolicy) {})
	domain("no name", "", func(p *apigen.SpaceDomainPolicy) { p.Name = "" })
	domain("a name of spaces", "", func(p *apigen.SpaceDomainPolicy) { p.Name = "  " })
	domain("a name with a trailing space", "", func(p *apigen.SpaceDomainPolicy) { p.Name = "public " })
	domain("a name of 64", "", func(p *apigen.SpaceDomainPolicy) { p.Name = strings.Repeat("a", 64) })
	domain("a name of 65", "", func(p *apigen.SpaceDomainPolicy) { p.Name = strings.Repeat("a", 65) })
	domain("a name of 64 two-byte characters", lengthsCountCharacters, func(p *apigen.SpaceDomainPolicy) { p.Name = strings.Repeat("é", 64) })
	domain("a name of 65 two-byte characters", "", func(p *apigen.SpaceDomainPolicy) { p.Name = strings.Repeat("é", 65) })
	domain("disabled, a deny", "", func(p *apigen.SpaceDomainPolicy) {
		p.Disabled = true
		p.Rule.Effect = apigen.SpaceDomainEffect{Value: apigen.SpaceDomainEffectValueOneof{Deny: &apigen.SpaceDomainDeny{}}}
	})
	domain("no effect", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Effect = apigen.SpaceDomainEffect{} })
	domain("no space list", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Spaces = apigen.AuthzSpaceSelector{} })
	domain("both space lists", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Spaces.AllSpacesExcluding = spaceList() })
	domain("an empty exact space list", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Spaces.ExactSpaces = spaceList() })
	domain("every space", "", func(p *apigen.SpaceDomainPolicy) {
		p.Rule.Selector.Spaces = apigen.AuthzSpaceSelector{AllSpacesExcluding: spaceList()}
	})
	domain("every space but two", "", func(p *apigen.SpaceDomainPolicy) {
		p.Rule.Selector.Spaces = apigen.AuthzSpaceSelector{AllSpacesExcluding: spaceList(3, 9)}
	})
	domain("spaces out of order", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Spaces.ExactSpaces = spaceList(2, 1) })
	domain("a space twice", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Spaces.ExactSpaces = spaceList(1, 1) })
	domain("excluded spaces out of order", "", func(p *apigen.SpaceDomainPolicy) {
		p.Rule.Selector.Spaces = apigen.AuthzSpaceSelector{AllSpacesExcluding: spaceList(9, 3)}
	})
	domain("256 spaces", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Spaces.ExactSpaces = spaceList(counting(256)...) })
	domain("257 spaces", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Spaces.ExactSpaces = spaceList(counting(257)...) })
	domain("no domain list", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Domains = apigen.DomainSelector{} })
	domain("both domain lists", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Domains.AllDomainsExcluding = domainList() })
	domain("an empty exact domain list", "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Domains.ExactDomains = domainList() })
	domain("every domain", "", func(p *apigen.SpaceDomainPolicy) {
		p.Rule.Selector.Domains = apigen.DomainSelector{AllDomainsExcluding: domainList()}
	})
	domain("every domain but one", "", func(p *apigen.SpaceDomainPolicy) {
		p.Rule.Selector.Domains = apigen.DomainSelector{AllDomainsExcluding: domainList("internal.example.com")}
	})
	for name, values := range map[string][]string{
		"domains out of order":           {"example.com", "*.example.com"},
		"a domain twice":                 {"example.com", "example.com"},
		"a domain in upper case":         {"Example.com"},
		"a domain with a trailing dot":   {"example.com."},
		"a domain with a leading space":  {" example.com"},
		"an empty domain":                {""},
		"a wildcard of nothing":          {"*."},
		"a bare wildcard":                {"*"},
		"a wildcard inside a name":       {"a.*.example.com"},
		"a wildcard of a wildcard":       {"*.*.example.com"},
		"a label that starts with -":     {"-a.example.com"},
		"a label that ends with -":       {"a-.example.com"},
		"an empty label":                 {"a..example.com"},
		"an underscore":                  {"a_b.example.com"},
		"an accent":                      {"café.example.com"},
		"a label of 63":                  {strings.Repeat("a", 63) + ".com"},
		"a label of 64":                  {strings.Repeat("a", 64) + ".com"},
		"a name of 253":                  {strings.Repeat("a.", 126) + "b"},
		"a name of 255":                  {strings.Repeat("a.", 127) + "b"},
		"a wildcard of a name of 253":    {"*." + strings.Repeat("a.", 126) + "b"},
		"one label":                      {"localhost"},
		"digits and an inner hyphen":     {"a-1.2b.example.com"},
		"a wildcard of a top level name": {"*.com"},
	} {
		domain(name, "", func(p *apigen.SpaceDomainPolicy) { p.Rule.Selector.Domains.ExactDomains = domainList(values...) })
	}
	domain("257 domains", "", func(p *apigen.SpaceDomainPolicy) {
		names := make([]string, 257)
		for i := range names {
			names[i] = string(rune('a'+i/26/26)) + string(rune('a'+i/26%26)) + string(rune('a'+i%26)) + ".example.com"
		}
		p.Rule.Selector.Domains.ExactDomains = domainList(names...)
	})

	node("as it is", "", func(p *apigen.NodeAccessPolicy) {})
	node("no name", "", func(p *apigen.NodeAccessPolicy) { p.Name = "" })
	node("a name with a leading space", "", func(p *apigen.NodeAccessPolicy) { p.Name = " workers" })
	node("a name of 65", "", func(p *apigen.NodeAccessPolicy) { p.Name = strings.Repeat("a", 65) })
	node("a name of 33 two-byte characters", lengthsCountCharacters, func(p *apigen.NodeAccessPolicy) { p.Name = strings.Repeat("é", 33) })
	node("a built-in that is no case", "", func(p *apigen.NodeAccessPolicy) { p.Builtin = 3 })
	node("the default built-in, disabled", "", func(p *apigen.NodeAccessPolicy) {
		p.Builtin, p.Disabled = apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT, true
	})
	node("a deny", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Effect = apigen.NodeAccessEffect{Value: apigen.NodeAccessEffectValueOneof{Deny: &apigen.NodeAccessDeny{}}}
	})
	node("no effect", "", func(p *apigen.NodeAccessPolicy) { p.Rule.Effect = apigen.NodeAccessEffect{} })
	node("no node list", "", func(p *apigen.NodeAccessPolicy) { p.Nodes = apigen.NodeSelector{} })
	node("both node lists", "", func(p *apigen.NodeAccessPolicy) { p.Nodes.AllNodesExcluding = nodeList() })
	node("an empty exact node list", "", func(p *apigen.NodeAccessPolicy) { p.Nodes.ExactNodes = nodeList() })
	node("every node", "", func(p *apigen.NodeAccessPolicy) { p.Nodes = apigen.NodeSelector{AllNodesExcluding: nodeList()} })
	node("nodes out of order", "", func(p *apigen.NodeAccessPolicy) { p.Nodes.ExactNodes = nodeList(2, 1) })
	node("a node twice", "", func(p *apigen.NodeAccessPolicy) { p.Nodes.ExactNodes = nodeList(2, 2) })
	node("excluded nodes out of order", "", func(p *apigen.NodeAccessPolicy) { p.Nodes = apigen.NodeSelector{AllNodesExcluding: nodeList(3, 2)} })
	node("256 nodes", "", func(p *apigen.NodeAccessPolicy) { p.Nodes.ExactNodes = nodeList(counting(256)...) })
	node("257 nodes", "", func(p *apigen.NodeAccessPolicy) { p.Nodes.ExactNodes = nodeList(counting(257)...) })
	node("no permission list", "", func(p *apigen.NodeAccessPolicy) { p.Rule.Selector.Permissions = apigen.NodePermissionSelector{} })
	node("both permission lists", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Selector.Permissions.AllPermissionsExcluding = permissionList()
	})
	node("an empty exact permission list", "", func(p *apigen.NodeAccessPolicy) { p.Rule.Selector.Permissions.ExactPermissions = permissionList() })
	node("every permission", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Selector.Permissions = apigen.NodePermissionSelector{AllPermissionsExcluding: permissionList()}
	})
	node("a permission twice", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Selector.Permissions.ExactPermissions = permissionList(run, run)
	})
	node("permission 0", "", func(p *apigen.NodeAccessPolicy) { p.Rule.Selector.Permissions.ExactPermissions = permissionList(0) })
	node("permission 2 excluded", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Selector.Permissions = apigen.NodePermissionSelector{AllPermissionsExcluding: permissionList(2)}
	})
	node("no space list", "", func(p *apigen.NodeAccessPolicy) { p.Rule.Selector.Spaces = apigen.AuthzSpaceSelector{} })
	node("both space lists", "", func(p *apigen.NodeAccessPolicy) { p.Rule.Selector.Spaces.ExactSpaces = spaceList(1) })
	node("an empty exact space list", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Selector.Spaces = apigen.AuthzSpaceSelector{ExactSpaces: spaceList()}
	})
	node("exact spaces", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Selector.Spaces = apigen.AuthzSpaceSelector{ExactSpaces: spaceList(0, 7)}
	})
	node("spaces out of order", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Selector.Spaces = apigen.AuthzSpaceSelector{ExactSpaces: spaceList(7, 0)}
	})
	node("an excluded space twice", "", func(p *apigen.NodeAccessPolicy) { p.Rule.Selector.Spaces.AllSpacesExcluding = spaceList(7, 7) })
	node("257 excluded spaces", "", func(p *apigen.NodeAccessPolicy) {
		p.Rule.Selector.Spaces.AllSpacesExcluding = spaceList(counting(257)...)
	})

	ref := func(version uint32) *apigen.PlainValueRef {
		return &apigen.PlainValueRef{PlainValueID: 4, Version: version}
	}
	config("as it is", "", func(s *apigen.SystemConfig) {})
	config("id 0", "", func(s *apigen.SystemConfig) { s.ID = 0 })
	config("id 2", "", func(s *apigen.SystemConfig) { s.ID = 2 })
	config("no prefix", "", func(s *apigen.SystemConfig) { s.NetworkUlaPrefix = nil })
	config("a prefix of seven bytes", "", func(s *apigen.SystemConfig) { s.NetworkUlaPrefix = append(s.NetworkUlaPrefix, 6) })
	config("a prefix that is not locally assigned", locallyAssignedPrefix, func(s *apigen.SystemConfig) { s.NetworkUlaPrefix[0] = 0xfc })
	config("a string setting with no value", "", func(s *apigen.SystemConfig) { s.Settings.Backup.S3Bucket = apigen.StringSetting{} })
	config("a bool setting with no value", "", func(s *apigen.SystemConfig) { s.Settings.Archive.Enabled = apigen.BoolSetting{} })
	config("no settings", "", func(s *apigen.SystemConfig) { s.Settings = apigen.ClusterSettings{} })
	config("a string setting that names a version", "", func(s *apigen.SystemConfig) {
		s.Settings.HttpWeb.Listen = apigen.StringSetting{Value: apigen.StringSettingValue{Value: apigen.StringSettingValueValueOneof{PlainValueRef: ref(2)}}}
	})
	config("a string setting that names version 0", "", func(s *apigen.SystemConfig) {
		s.Settings.Cluster.Listen = apigen.StringSetting{Value: apigen.StringSettingValue{Value: apigen.StringSettingValueValueOneof{PlainValueRef: ref(0)}}}
	})
	config("a bool setting that names a version", "", func(s *apigen.SystemConfig) {
		s.Settings.Auth.RequirePasskey = apigen.BoolSetting{Value: apigen.BoolSettingValue{Value: apigen.BoolSettingValueValueOneof{PlainValueRef: ref(1)}}}
	})
	config("a bool setting that names version 0", "", func(s *apigen.SystemConfig) {
		s.Settings.LargeAssets.KeepLocalCopy = apigen.BoolSetting{Value: apigen.BoolSettingValue{Value: apigen.BoolSettingValueValueOneof{PlainValueRef: ref(0)}}}
	})
	config("secrets that name versions", "", func(s *apigen.SystemConfig) {
		s.Settings.HttpsWeb.TlsCertPem = apigen.Some(apigen.SecretRef{SecretID: 9, Version: 1})
		s.Settings.Repo.GithubToken = apigen.Some(apigen.SecretRef{SecretID: 8, Version: 3})
		s.Settings.Backup.S3SecretAccessKey = apigen.Some(apigen.SecretRef{SecretID: 7, Version: 2})
		s.Settings.LargeAssets.S3SecretAccessKey = apigen.Some(apigen.SecretRef{SecretID: 6, Version: 1})
	})
	config("a certificate that names version 0", "", func(s *apigen.SystemConfig) {
		s.Settings.HttpsWeb.TlsCertPem = apigen.Some(apigen.SecretRef{SecretID: 9})
	})
	config("a token that names version 0", "", func(s *apigen.SystemConfig) { s.Settings.Repo.GithubToken = apigen.Some(apigen.SecretRef{SecretID: 9}) })
	config("a backup key that names version 0", "", func(s *apigen.SystemConfig) {
		s.Settings.Backup.S3SecretAccessKey = apigen.Some(apigen.SecretRef{SecretID: 9})
	})
	config("a large asset key that names version 0", "", func(s *apigen.SystemConfig) {
		s.Settings.LargeAssets.S3SecretAccessKey = apigen.Some(apigen.SecretRef{SecretID: 9})
	})
	return out
}

func counting(n int) []uint64 {
	out := make([]uint64, n)
	for i := range out {
		out[i] = uint64(i + 1)
	}
	return out
}

func TestTheValueCheckAgreesWithShapeAndValidate(t *testing.T) {
	// What each exception answers: today's checks, and the value check.
	exceptions := map[string][2]bool{
		lengthsCountCharacters: {false, true},
		denyThroughExclusions:  {true, false},
		boundOfAReference:      {false, true},
		builtinStaysEnabled:    {true, false},
		locallyAssignedPrefix:  {true, false},
	}
	met := map[string]bool{}
	accepted, refused := 0, 0
	for _, c := range accessCheckCases() {
		today := Shape(c.entity) == nil && c.entity.Validate() == nil
		check := c.entity.CheckValue()
		now := check.OK()
		if c.exception == "" {
			if today != now {
				t.Errorf("%s: Shape and Validate accept = %v (%v, %v), the value check accepts = %v (%v, %d not of type)",
					c.name, today, Shape(c.entity), c.entity.Validate(), now, lawNames(check.Laws), len(check.NotOfType))
			}
			if now {
				accepted++
			} else {
				refused++
			}
			continue
		}
		want, ok := exceptions[c.exception]
		if !ok {
			t.Fatalf("%s: no exception %q", c.name, c.exception)
		}
		met[c.exception] = true
		if today != want[0] || now != want[1] {
			t.Errorf("%s (%s): Shape and Validate accept = %v, the value check accepts = %v, want %v and %v",
				c.name, c.exception, today, now, want[0], want[1])
		}
	}
	for name := range exceptions {
		if !met[name] {
			t.Errorf("no case of the exception %q", name)
		}
	}
	t.Logf("%d cases accepted by both, %d refused by both", accepted, refused)
	if accepted < 30 || refused < 100 {
		t.Errorf("the corpus is thin: %d accepted, %d refused", accepted, refused)
	}
}

func lawNames(vs apigen.Violations) []string {
	out := make([]string, len(vs))
	for i := range vs {
		out[i] = vs[i].Law.Law().String()
	}
	return out
}
