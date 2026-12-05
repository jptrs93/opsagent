// Package laws holds the indexes the laws of the state are checked against.
// An index is a set of entries, and every entry is contributed by one
// entity: Entries gives the entries of an entity, so the entries a write
// adds and removes follow from the entity before and after it.
package laws

import (
	"fmt"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
)

// Kind names an index.
type Kind uint8

const (
	// Name: Type is an entity type whose names are unique and S a name.
	Name Kind = iota + 1
	// DeploymentIdentity: A is the node, B the space and S the name of a
	// deployment.
	DeploymentIdentity
	// Volume: A is a volume id. Its holders are the deployments that resolve
	// to the volume.
	Volume
	// Placement: A is a node and B a space. Its holders are the deployments
	// of the space placed on the node.
	Placement
	// VaultKey: A is a space, B a vault directory (0 is the root of the
	// space) and S a key. Secrets, plain values and vault directories share
	// the keys of a directory.
	VaultKey
	// AssetKey: A is a space, B an asset directory (0 is the root of the
	// space) and S a key. Assets and asset directories share them.
	AssetKey
	// Ref: Type and A name an entity. Its holders are the entities that
	// refer to it: by the space or the directory they are in, by a policy
	// or a grant that names it, and by a deployment or the cluster settings
	// that pin a value of it.
	Ref
	// Routes is one key with no holder. The law that every published
	// hostname is allowed by the space domain policies is checked for it.
	Routes
	// Admins is one key with no holder. The law that a write does not take
	// the last grant that lets a user give grants is checked for it.
	Admins
)

// Key is one key of one index. The fields a kind does not use are zero.
type Key struct {
	Kind Kind
	Type apigen.CoreEntityType
	A, B uint64
	S    string
}

func (k Key) String() string {
	return fmt.Sprintf("%d/%d/%d/%d/%q", k.Kind, k.Type, k.A, k.B, k.S)
}

// Holder is the entity that contributes an entry.
type Holder struct {
	Type apigen.CoreEntityType
	ID   uint64
}

// RefTo is the key under which the referrers of an entity are held.
func RefTo(t apigen.CoreEntityType, id uint64) Key { return Key{Kind: Ref, Type: t, A: id} }

func spaceRef(id uint64) Key { return RefTo(apigen.CoreEntityType_CORE_ENTITY_SPACE, id) }

func directory(id apigen.Maybe[uint64]) uint64 {
	if id.Present {
		return id.Value
	}
	return 0
}

func spaceSelector(sel apigen.AuthzSpaceSelector) []uint64 {
	return append(slices.Clone(sel.ExactSpaces.Value.Values), sel.AllSpacesExcluding.Value.Values...)
}

// GrantSpaces is the spaces a grant names: in the selector of its rule, or
// bound to an argument of its template.
func GrantSpaces(g *apigen.AuthzGrant) []uint64 {
	source := g.Grant.Value
	if source.Rule != nil {
		return spaceSelector(source.Rule.Selector.Spaces)
	}
	var out []uint64
	if source.Template != nil {
		for _, binding := range source.Template.Args {
			if v := binding.Values.Value.Spaces; v != nil {
				out = append(out, v.Values...)
			}
		}
	}
	return out
}

// TemplateSpaces is the spaces the rules of a grant template name.
func TemplateSpaces(t *apigen.AuthzGrantTemplate) []uint64 {
	var out []uint64
	for _, rule := range t.Spec.Rules {
		if s := rule.Selector.Spaces.Value.Selector; s != nil {
			out = append(out, spaceSelector(*s)...)
		}
	}
	return out
}

// Entries is the entries the entity e of type t contributes. A nil entity,
// and an entity of a type that contributes none, has no entries.
func Entries(t apigen.CoreEntityType, e *apigen.CoreEntity) []Key {
	if e == nil {
		return nil
	}
	var out []Key
	add := func(keys ...Key) {
		for _, k := range keys {
			if !slices.Contains(out, k) {
				out = append(out, k)
			}
		}
	}
	spaces := func(ids []uint64) {
		for _, id := range ids {
			add(spaceRef(id))
		}
	}
	switch v := &e.Value; t {
	case apigen.CoreEntityType_CORE_ENTITY_SPACE:
		add(Key{Kind: Name, Type: t, S: v.Space.Name})
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		d := v.Deployment
		node := d.PlacementNodeID()
		add(
			Key{Kind: DeploymentIdentity, A: node, B: d.SpaceID, S: d.Name},
			Key{Kind: Volume, A: d.ResolvedVolumeID()},
			Key{Kind: Placement, A: node, B: d.SpaceID},
			spaceRef(d.SpaceID),
			RefTo(apigen.CoreEntityType_CORE_ENTITY_NODE, node),
		)
		record := &apigen.DeploymentRecord{Deployment: *d}
		for _, ref := range runtimeinputs.SecretRefs(record) {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_SECRET, ref.ID))
		}
		for _, ref := range runtimeinputs.PlainValueRefs(record) {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref.ID))
		}
		for _, ref := range runtimeinputs.RequiredAssetRefs(record) {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_ASSET, ref.Ref.ID))
		}
	case apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:
		settings := &v.SystemConfig.Settings
		for _, ref := range settings.SecretRefs() {
			if ref.Ref.Present && ref.Ref.Value.Valid() {
				add(RefTo(apigen.CoreEntityType_CORE_ENTITY_SECRET, ref.Ref.Value.SecretID))
			}
		}
		for _, ref := range settings.PlainValueRefs() {
			if ref.Ref != nil && ref.Ref.Valid() {
				add(RefTo(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref.Ref.PlainValueID))
			}
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		add(Key{Kind: Name, Type: t, S: v.Node.Operator.Name})
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		s := v.Secret
		add(Key{Kind: VaultKey, A: s.SpaceID, B: directory(s.Fs.DirectoryID), S: s.Fs.Key}, spaceRef(s.SpaceID))
		if s.Fs.DirectoryID.Present {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, s.Fs.DirectoryID.Value))
		}
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		p := v.PlainValue
		add(Key{Kind: VaultKey, A: p.SpaceID, B: directory(p.Fs.DirectoryID), S: p.Fs.Key}, spaceRef(p.SpaceID))
		if p.Fs.DirectoryID.Present {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, p.Fs.DirectoryID.Value))
		}
	case apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:
		d := v.VaultDirectory
		add(Key{Kind: VaultKey, A: d.SpaceID, B: directory(d.ParentID), S: d.Key}, spaceRef(d.SpaceID))
		if d.ParentID.Present {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, d.ParentID.Value))
		}
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		a := v.Asset
		add(Key{Kind: AssetKey, A: a.SpaceID, B: directory(a.Fs.DirectoryID), S: a.Fs.Key}, spaceRef(a.SpaceID))
		if a.Fs.DirectoryID.Present {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, a.Fs.DirectoryID.Value))
		}
	case apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:
		d := v.AssetDirectory
		add(Key{Kind: AssetKey, A: d.SpaceID, B: directory(d.ParentID), S: d.Key}, spaceRef(d.SpaceID))
		if d.ParentID.Present {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, d.ParentID.Value))
		}
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		for _, peer := range []apigen.NetworkPolicyPeer{v.NetworkPolicy.Source, v.NetworkPolicy.Destination} {
			if s := peer.Target.Value.Space; s != nil {
				add(spaceRef(s.SpaceID))
			}
		}
	case apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:
		add(Key{Kind: Name, Type: t, S: v.SpaceDomainPolicy.Name})
		spaces(domainpolicy.NamedSpaces(&v.SpaceDomainPolicy.Rule))
	case apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
		add(Key{Kind: Name, Type: t, S: v.NodeAccessPolicy.Name})
		spaces(nodeaccess.NamedSpaces(v.NodeAccessPolicy))
		for _, id := range nodeaccess.NamedNodes(v.NodeAccessPolicy) {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_NODE, id))
		}
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		g := v.AuthzGrant
		if g.Name.Present {
			add(Key{Kind: Name, Type: t, S: g.Name.Value})
		}
		if template := g.Grant.Value.Template; template != nil {
			add(RefTo(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, template.TemplateID))
		}
		spaces(GrantSpaces(g))
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		add(Key{Kind: Name, Type: t, S: v.AuthzGrantTemplate.Name})
		spaces(TemplateSpaces(v.AuthzGrantTemplate))
	}
	return out
}

// DefaultSpaceID is the space every cluster has from its genesis. A value of
// it is readable from every space.
const DefaultSpaceID uint64 = 1
