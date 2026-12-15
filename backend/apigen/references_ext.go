package apigen

import "slices"

// Reference identifies a target and the field that names it.
type Reference struct {
	Type CoreEntityType
	ID   uint64
	At   At
}

// References is every reference the entity holds to another entity. It
// covers the entity types whose references are written here: a directory, a
// secret, a plain value, an asset, a deployment, a network policy, a space
// domain policy, a node access policy, a grant, a grant template, the
// system config, a node and an agent session invite. An instance session may
// outlive its instance, node and service account.
func (e *CoreEntity) References() []Reference {
	var out []Reference
	at := At{}
	add := func(t CoreEntityType, id uint64, at At) {
		out = append(out, Reference{Type: t, ID: id, At: at})
	}
	directory := func(t CoreEntityType, id Maybe[uint64], at At) {
		if id.Present {
			add(t, id.Value, at)
		}
	}
	switch v := e.Value; {
	case v.VaultDirectory != nil:
		add(CoreEntityType_CORE_ENTITY_SPACE, v.VaultDirectory.SpaceID, at.F(2))
		directory(CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, v.VaultDirectory.ParentID, at.F(4))
	case v.AssetDirectory != nil:
		add(CoreEntityType_CORE_ENTITY_SPACE, v.AssetDirectory.SpaceID, at.F(2))
		directory(CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, v.AssetDirectory.ParentID, at.F(4))
	case v.Secret != nil:
		if v.Secret.SpaceID != 0 {
			add(CoreEntityType_CORE_ENTITY_SPACE, v.Secret.SpaceID, at.F(3))
		}
		directory(CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, v.Secret.Fs.DirectoryID, at.F(2).F(2))
	case v.PlainValue != nil:
		add(CoreEntityType_CORE_ENTITY_SPACE, v.PlainValue.SpaceID, at.F(3))
		directory(CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, v.PlainValue.Fs.DirectoryID, at.F(2).F(2))
	case v.Asset != nil:
		add(CoreEntityType_CORE_ENTITY_SPACE, v.Asset.SpaceID, at.F(3))
		directory(CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, v.Asset.Fs.DirectoryID, at.F(2).F(2))
	case v.Deployment != nil:
		out = append(out, v.Deployment.references(at)...)
	case v.NetworkPolicy != nil:
		peer := func(p *NetworkPolicyPeer, at At) {
			switch t := p.Target.Value; {
			case t.Space != nil:
				add(CoreEntityType_CORE_ENTITY_SPACE, t.Space.SpaceID, at.F(1).Alt(1).F(1))
			case t.Deployment != nil:
				add(CoreEntityType_CORE_ENTITY_DEPLOYMENT, t.Deployment.DeploymentID, at.F(1).Alt(2).F(1))
			}
		}
		peer(&v.NetworkPolicy.Source, at.F(3))
		peer(&v.NetworkPolicy.Destination, at.F(4))
	case v.SpaceDomainPolicy != nil:
		out = v.SpaceDomainPolicy.Rule.Selector.Spaces.references(out, at.F(4).F(2).F(1))
	case v.NodeAccessPolicy != nil:
		p := v.NodeAccessPolicy
		out = listed(out, CoreEntityType_CORE_ENTITY_NODE, p.Nodes.ExactNodes.Value.Values, at.F(5).F(1))
		out = listed(out, CoreEntityType_CORE_ENTITY_NODE, p.Nodes.AllNodesExcluding.Value.Values, at.F(5).F(2))
		out = p.Rule.Selector.Spaces.references(out, at.F(6).F(2).F(2))
	case v.AuthzGrant != nil:
		g := v.AuthzGrant
		out = listed(out, CoreEntityType_CORE_ENTITY_USER, g.Users.ExactUsers.Value.Values, at.F(5).F(1))
		out = listed(out, CoreEntityType_CORE_ENTITY_USER, g.Users.AllUsersExcluding.Value.Values, at.F(5).F(2))
		out = listed(out, CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT, g.Users.ExactServiceAccounts.Value.Values, at.F(5).F(3))
		out = g.Grant.references(out, at.F(6))
	case v.AuthzGrantTemplate != nil:
		for i, rule := range v.AuthzGrantTemplate.Spec.Rules {
			k := rule.Kind.Value
			pos := at.F(4).F(2).I(i).F(2)
			switch {
			case k.Deployment != nil:
				scope := k.Deployment.Scope.Value
				out = scope.Spaces.refs(out, pos.Alt(1).F(2).Alt(2))
				out = scope.Deployments.refs(out, pos.Alt(1).F(2).Alt(3))
			case k.Secret != nil:
				out = k.Secret.Spaces.Value.Spaces.refs(out, pos.Alt(2).F(2).Alt(2))
			case k.PlainValue != nil:
				out = k.PlainValue.Spaces.Value.Spaces.refs(out, pos.Alt(3).F(2).Alt(2))
			case k.Asset != nil:
				out = k.Asset.Spaces.Value.Spaces.refs(out, pos.Alt(4).F(2).Alt(2))
			case k.ServiceAccount != nil:
				out = k.ServiceAccount.ServiceAccounts.Value.Value.ServiceAccounts.refs(out, pos.Alt(6).F(2).Alt(2))
			}
		}
	case v.Node != nil:
		if v.Node.Profile.Present {
			add(CoreEntityType_CORE_ENTITY_NODE_PROFILE, v.Node.Profile.Value, at.F(9))
		}
	case v.AgentSessionInvite != nil:
		add(CoreEntityType_CORE_ENTITY_USER, v.AgentSessionInvite.UserID, at.F(8))
	case v.SystemConfig != nil:
		for _, pin := range v.SystemConfig.Pins() {
			add(pin.Type, pin.Ref.ID, pin.At.F(1))
		}
	}
	return out
}

// listed adds a reference for every id of the list at the place at.
func listed(out []Reference, t CoreEntityType, ids []uint64, at At) []Reference {
	for i, id := range ids {
		out = append(out, Reference{Type: t, ID: id, At: at.I(i)})
	}
	return out
}

func (s *AuthzSpaceSelector) references(out []Reference, at At) []Reference {
	out = listed(out, CoreEntityType_CORE_ENTITY_SPACE, s.ExactSpaces.Value.Values, at.F(1))
	return listed(out, CoreEntityType_CORE_ENTITY_SPACE, s.AllSpacesExcluding.Value.Values, at.F(2))
}

// Pins is every value version the settings of the system config pin: a
// secret, and the plain value that a setting takes its value from.
func (c *SystemConfig) Pins() []Pin {
	var out []Pin
	s, at := &c.Settings, At{}.F(2)
	secret := func(group, setting uint64, r Maybe[SecretRef]) {
		if r.Present {
			out = append(out, Pin{CoreEntityType_CORE_ENTITY_SECRET, r.Value.Ref(), at.F(group).F(setting)})
		}
	}
	plain := func(group, setting uint64, r *PlainValueRef) {
		if r != nil {
			out = append(out, Pin{CoreEntityType_CORE_ENTITY_PLAIN_VALUE, r.Ref(), at.F(group).F(setting).F(1).Alt(2)})
		}
	}
	text := func(group, setting uint64, v *StringSetting) { plain(group, setting, v.Value.Value.PlainValueRef) }
	flag := func(group, setting uint64, v *BoolSetting) { plain(group, setting, v.Value.Value.PlainValueRef) }
	flag(1, 1, &s.HttpWeb.Enabled)
	text(1, 2, &s.HttpWeb.Listen)
	flag(2, 1, &s.HttpsWeb.Enabled)
	text(2, 2, &s.HttpsWeb.Listen)
	flag(2, 3, &s.HttpsWeb.TlsSelfManaged)
	secret(2, 4, s.HttpsWeb.TlsCertPem)
	text(2, 5, &s.HttpsWeb.AcmeHosts)
	text(2, 6, &s.HttpsWeb.AcmeEmail)
	text(3, 1, &s.Cluster.Listen)
	secret(4, 1, s.Repo.GithubToken)
	flag(5, 1, &s.Backup.Enabled)
	text(5, 2, &s.Backup.S3AccessKeyID)
	secret(5, 3, s.Backup.S3SecretAccessKey)
	text(5, 4, &s.Backup.S3Bucket)
	text(5, 5, &s.Backup.S3Path)
	text(5, 6, &s.Backup.S3Region)
	text(5, 7, &s.Backup.S3Endpoint)
	flag(6, 1, &s.LargeAssets.UseSeparateS3)
	text(6, 2, &s.LargeAssets.S3AccessKeyID)
	secret(6, 3, s.LargeAssets.S3SecretAccessKey)
	text(6, 4, &s.LargeAssets.S3Bucket)
	text(6, 5, &s.LargeAssets.S3Path)
	text(6, 6, &s.LargeAssets.S3Region)
	text(6, 7, &s.LargeAssets.S3Endpoint)
	flag(6, 8, &s.LargeAssets.KeepLocalCopy)
	flag(7, 1, &s.Auth.PasswordLoginEnabled)
	flag(7, 2, &s.Auth.RequirePasskey)
	flag(8, 1, &s.Archive.Enabled)
	text(8, 2, &s.Archive.S3Path)
	return out
}

// Pin is a version of a secret, a plain value or an asset that a deployment
// pins, with the place of the reference in the deployment: the id is its
// field 1 and the version its field 2.
type Pin struct {
	Type CoreEntityType
	Ref  ValueRef
	At   At
}

// Pins is every value version the deployment pins: the certificate of an
// ingress route, the environment in the order of its keys, and the asset
// mounts.
func (d *Deployment) Pins() []Pin {
	var out []Pin
	at := At{}
	for i := range d.Spec.Networking.Ingress {
		https := d.Spec.Networking.Ingress[i].Config.Value.Https
		if https == nil || !https.CertSource.Present || https.CertSource.Value.Value.Secret == nil {
			continue
		}
		ref := https.CertSource.Value.Value.Secret.Secret.Ref()
		out = append(out, Pin{CoreEntityType_CORE_ENTITY_SECRET, ref, at.F(4).F(2).F(3).I(i).F(3).Alt(2).F(7).Alt(2).F(1)})
	}
	container := d.Spec.Workload.Value.Container
	if container == nil {
		return out
	}
	runtime := at.F(4).F(1).Alt(1).F(2)
	for _, key := range sortedKeys(container.Runtime.EnvVars) {
		env := runtime.F(2).K(key)
		switch value := container.Runtime.EnvVars[key].Value; {
		case value.Secret != nil:
			out = append(out, Pin{CoreEntityType_CORE_ENTITY_SECRET, value.Secret.Secret.Ref(), env.Alt(2).F(1)})
		case value.PlainValue != nil:
			out = append(out, Pin{CoreEntityType_CORE_ENTITY_PLAIN_VALUE, value.PlainValue.PlainValue.Ref(), env.Alt(3).F(1)})
		case value.Asset != nil:
			out = append(out, Pin{CoreEntityType_CORE_ENTITY_ASSET, value.Asset.Asset.Ref(), env.Alt(4).F(2)})
		}
	}
	for i := range container.Runtime.AssetMounts {
		out = append(out, Pin{CoreEntityType_CORE_ENTITY_ASSET, container.Runtime.AssetMounts[i].Asset.Ref(), runtime.F(8).I(i).F(1)})
	}
	return out
}

func sortedKeys[V any](m map[string]V) []string {
	keys := make([]string, 0, len(m))
	for key := range m {
		keys = append(keys, key)
	}
	slices.Sort(keys)
	return keys
}

func (d *Deployment) references(at At) []Reference {
	out := []Reference{{CoreEntityType_CORE_ENTITY_SPACE, d.SpaceID, at.F(3)}}
	if account := d.Spec.ServiceAccount; account.Present {
		out = append(out, Reference{CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT, account.Value, at.F(4).F(3)})
	}
	if placement := d.Scheduling.Placement.Value.DedicatedNodes; placement != nil {
		for i, node := range placement.Nodes {
			out = append(out, Reference{CoreEntityType_CORE_ENTITY_NODE, node, at.F(5).F(2).Alt(1).F(1).I(i)})
		}
	}
	for i := range d.Spec.Networking.Ingress {
		listen := d.Spec.Networking.Ingress[i].Listen
		for j := range listen {
			if node := listen[j].Node; node.Present && node.Value.Value.Specific != nil {
				out = append(out, Reference{CoreEntityType_CORE_ENTITY_NODE, node.Value.Value.Specific.NodeID, at.F(4).F(2).F(3).I(i).F(2).I(j).F(1).Alt(2).F(1)})
			}
		}
	}
	if container := d.Spec.Workload.Value.Container; container != nil {
		runtime := at.F(4).F(1).Alt(1).F(2)
		for _, key := range sortedKeys(container.Runtime.EnvVars) {
			if address := container.Runtime.EnvVars[key].Value.Address; address != nil {
				env := runtime.F(2).K(key).Alt(5)
				out = append(out,
					Reference{CoreEntityType_CORE_ENTITY_DEPLOYMENT, address.DeploymentID, env.F(1)},
					Reference{CoreEntityType_CORE_ENTITY_SPACE, address.SpaceID, env.F(2)})
			}
		}
		for i := range container.Runtime.CrossDeploymentMounts {
			out = append(out, Reference{CoreEntityType_CORE_ENTITY_DEPLOYMENT, container.Runtime.CrossDeploymentMounts[i].DeploymentID, runtime.F(6).I(i).F(1)})
		}
	}
	for _, pin := range d.Pins() {
		out = append(out, Reference{pin.Type, pin.Ref.ID, pin.At.F(1)})
	}
	return out
}

func (s *AuthzSpaceScope) refs(out []Reference, at At) []Reference {
	if s == nil {
		return out
	}
	return listed(out, CoreEntityType_CORE_ENTITY_SPACE, s.ExactSpaces.Value.Values, at.F(1))
}

func (d *AuthzDeploymentValues) refs(out []Reference, at At) []Reference {
	if d == nil {
		return out
	}
	return listed(out, CoreEntityType_CORE_ENTITY_DEPLOYMENT, d.Values, at.F(1))
}

func (a *AuthzServiceAccountValues) refs(out []Reference, at At) []Reference {
	if a == nil {
		return out
	}
	return listed(out, CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT, a.Values, at.F(1))
}

// References lists the targets named by an invite or approval offer.
func (g *AuthzGrantSource) References() []Reference {
	return g.references(nil, At{})
}

func (g *AuthzGrantSource) references(out []Reference, at At) []Reference {
	if t := g.Value.Template; t != nil {
		out = append(out, Reference{CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, t.TemplateID, at.Alt(2).F(1)})
		for i, b := range t.Args {
			v := b.Values.Value
			pos := at.Alt(2).F(2).I(i).F(2)
			if v.Spaces != nil {
				out = listed(out, CoreEntityType_CORE_ENTITY_SPACE, v.Spaces.Values, pos.Alt(1).F(1))
			}
			out = v.Deployments.refs(out, pos.Alt(2))
			out = v.ServiceAccounts.refs(out, pos.Alt(3))
		}
		return out
	}
	for i, rule := range g.Value.Rules.Rules {
		k := rule.Kind.Value
		pos := at.Alt(1).F(1).I(i).F(2)
		switch {
		case k.Deployment != nil:
			scope := k.Deployment.Scope.Value
			out = scope.Spaces.refs(out, pos.Alt(1).F(2).Alt(1))
			out = scope.Deployments.refs(out, pos.Alt(1).F(2).Alt(2))
		case k.Secret != nil:
			out = k.Secret.Spaces.refs(out, pos.Alt(2).F(2))
		case k.PlainValue != nil:
			out = k.PlainValue.Spaces.refs(out, pos.Alt(3).F(2))
		case k.Asset != nil:
			out = k.Asset.Spaces.refs(out, pos.Alt(4).F(2))
		case k.ServiceAccount != nil:
			out = listed(out, CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT, k.ServiceAccount.ServiceAccounts.Value.Values, pos.Alt(6).F(2))
		}
	}
	return out
}
