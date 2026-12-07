// Package laws holds the indexes the laws of the state are checked against.
// An index is a set of entries, and every entry is contributed by one
// entity: Entries gives the entries of an entity, so the entries a write
// adds and removes follow from the entity before and after it.
package laws

import (
	"fmt"
	"slices"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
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
// and an entity of a type that contributes none, has no entries. The
// references of an entity are the ones its reference walk states
// (CoreEntity.References), so the index and the place of a reference in a
// refusal come from one walk.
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
		)
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		add(Key{Kind: Name, Type: t, S: v.Node.Operator.Name})
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		s := v.Secret
		add(Key{Kind: VaultKey, A: s.SpaceID, B: directory(s.Fs.DirectoryID), S: s.Fs.Key})
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		p := v.PlainValue
		add(Key{Kind: VaultKey, A: p.SpaceID, B: directory(p.Fs.DirectoryID), S: p.Fs.Key})
	case apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:
		d := v.VaultDirectory
		add(Key{Kind: VaultKey, A: d.SpaceID, B: directory(d.ParentID), S: d.Key})
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		a := v.Asset
		add(Key{Kind: AssetKey, A: a.SpaceID, B: directory(a.Fs.DirectoryID), S: a.Fs.Key})
	case apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:
		d := v.AssetDirectory
		add(Key{Kind: AssetKey, A: d.SpaceID, B: directory(d.ParentID), S: d.Key})
	case apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:
		add(Key{Kind: Name, Type: t, S: v.SpaceDomainPolicy.Name})
	case apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
		add(Key{Kind: Name, Type: t, S: v.NodeAccessPolicy.Name})
	case apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE:
		add(Key{Kind: Name, Type: t, S: v.NodeProfile.Name})
	case apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT:
		add(Key{Kind: Name, Type: t, S: v.ServiceAccount.Name})
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		if g := v.AuthzGrant; g.Name.Present {
			add(Key{Kind: Name, Type: t, S: g.Name.Value})
		}
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		add(Key{Kind: Name, Type: t, S: v.AuthzGrantTemplate.Name})
	case apigen.CoreEntityType_CORE_ENTITY_USER:
		if u := v.User; u.Name.Present && u.Status != apigen.UserStatus_USER_STATUS_REJECTED {
			add(Key{Kind: Name, Type: t, S: strings.TrimSpace(u.Name.Value)})
		}
	}
	for _, r := range e.References() {
		add(RefTo(r.Type, r.ID))
	}
	return out
}

// DefaultSpaceID is the space every cluster has from its genesis. A value of
// it is readable from every space.
const DefaultSpaceID uint64 = 1
