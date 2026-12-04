package write

import (
	"errors"
	"fmt"
	"sort"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/networkpolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodeaccesspolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/spacedomainpolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

// Law is one law of the state. It is checked for the keys of its index that
// a write made dirty, against the state the write would leave.
type Law struct {
	Kind  laws.Kind
	Check func(v *View, keys []laws.Key) error
	// Marks is the keys a mutation makes dirty beside the keys whose holders
	// it changes: a law that reads a second input states here which keys a
	// change of that input affects.
	Marks func(v *View, c *Change) []laws.Key
}

func each(check func(v *View, k laws.Key) error) func(v *View, keys []laws.Key) error {
	return func(v *View, keys []laws.Key) error {
		for _, k := range keys {
			if err := check(v, k); err != nil {
				return err
			}
		}
		return nil
	}
}

var (
	ErrSpaceNameTaken = errors.New("a space with this name exists")
	ErrSpaceNotFound  = errors.New("space not found")
)

// InUseError refuses the delete of a space that others refer to. Uses counts
// the referrers of each type.
type InUseError struct {
	Uses map[apigen.CoreEntityType]int
}

var useNames = map[apigen.CoreEntityType][2]string{
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:           {"deployment", "deployments"},
	apigen.CoreEntityType_CORE_ENTITY_SECRET:               {"secret", "secrets"},
	apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:          {"plain value", "plain values"},
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:      {"vault directory", "vault directories"},
	apigen.CoreEntityType_CORE_ENTITY_ASSET:                {"asset", "assets"},
	apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:      {"asset directory", "asset directories"},
	apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:       {"network policy", "network policies"},
	apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:  {"domain policy", "domain policies"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:   {"node access policy", "node access policies"},
	apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:          {"access grant", "access grants"},
	apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE: {"access grant template", "access grant templates"},
}

func (e *InUseError) Error() string {
	types := make([]apigen.CoreEntityType, 0, len(e.Uses))
	for t := range e.Uses {
		types = append(types, t)
	}
	sort.Slice(types, func(i, j int) bool { return types[i] < types[j] })
	parts := make([]string, 0, len(types))
	for _, t := range types {
		names, n := useNames[t], e.Uses[t]
		name := names[1]
		if n == 1 {
			name = names[0]
		}
		parts = append(parts, fmt.Sprintf("%d %s", n, name))
	}
	return "Space is still in use: " + strings.Join(parts, ", ")
}

func stateLaws() []Law {
	return []Law{
		{Kind: laws.Name, Check: each(unique(func(k laws.Key) error { return nameTaken[k.Type] }))},
		{Kind: laws.VaultKey, Check: each(unique(func(laws.Key) error { return values.ErrAlreadyExists }))},
		{Kind: laws.AssetKey, Check: each(unique(func(laws.Key) error { return assets.ErrAssetAlreadyExists }))},
		{Kind: laws.DeploymentIdentity, Check: each(unique(func(laws.Key) error { return deployments.DuplicateErr }))},
		{Kind: laws.Volume, Check: each(volumeHeldOnce)},
		{Kind: laws.Ref, Check: each(referenceExists), Marks: func(_ *View, c *Change) []laws.Key {
			if c.After != nil {
				return nil
			}
			return []laws.Key{laws.RefTo(c.Type, c.ID)}
		}},
		{Kind: laws.Placement, Check: placementsAllowed, Marks: func(v *View, c *Change) []laws.Key {
			if c.Type != nodeAccessPolicyT {
				return nil
			}
			return v.index.KeysOf(laws.Placement)
		}},
		{Kind: laws.Admins, Check: adminRemains, Marks: func(_ *View, c *Change) []laws.Key {
			if c.Type != grantT && c.Type != grantTemplateT {
				return nil
			}
			return []laws.Key{{Kind: laws.Admins}}
		}},
		{Kind: laws.Routes, Check: routesAllowed, Marks: func(_ *View, c *Change) []laws.Key {
			if c.Type != spaceDomainPolicyT {
				return nil
			}
			return []laws.Key{{Kind: laws.Routes}}
		}},
	}
}

// unique is the law that a key has one holder. It is refused against the
// mutation of the write that takes a key another entity holds.
func unique(taken func(laws.Key) error) func(v *View, k laws.Key) error {
	return func(v *View, k laws.Key) error {
		holders := v.Holders(k)
		if len(holders) < 2 {
			return nil
		}
		if c := v.written(holders); c != nil {
			return c.refuse(taken(k))
		}
		return fmt.Errorf("the key %v has the holders %v, none of them written by this write", k, holders)
	}
}

var nameTaken = map[apigen.CoreEntityType]error{
	apigen.CoreEntityType_CORE_ENTITY_SPACE: ErrSpaceNameTaken,
	spaceDomainPolicyT:                      spacedomainpolicies.DuplicateNameErr,
	nodeAccessPolicyT:                       nodeaccesspolicies.DuplicateNameErr,
	nodeT:                                   nodes.ErrDuplicateNodeName,
	grantT:                                  authz.ErrGrantNameTaken,
	grantTemplateT:                          authz.ErrNameTaken,
}

// missing is the refusal of a reference to an entity that does not exist,
// by the type referred to. missingFrom states the refusals a referrer type
// has of its own.
var missing = map[apigen.CoreEntityType]error{
	apigen.CoreEntityType_CORE_ENTITY_SPACE:           ErrSpaceNotFound,
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY: values.ErrDirectoryNotFound,
	apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY: assets.ErrDirectoryNotFound,
	grantTemplateT: authz.ErrNotFound,
}

var missingFrom = map[[2]apigen.CoreEntityType]error{
	{spaceDomainPolicyT, apigen.CoreEntityType_CORE_ENTITY_SPACE}: spacedomainpolicies.SpaceNotFoundErr,
	{nodeAccessPolicyT, apigen.CoreEntityType_CORE_ENTITY_SPACE}:  nodeaccesspolicies.SpaceNotFoundErr,
	{nodeAccessPolicyT, apigen.CoreEntityType_CORE_ENTITY_NODE}:   nodeaccesspolicies.NodeNotFoundErr,
	{networkPolicyT, apigen.CoreEntityType_CORE_ENTITY_SPACE}:     networkpolicies.PeerNotFoundErr,
}

var held = map[apigen.CoreEntityType]error{
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY: values.ErrDirectoryNotEmpty,
	apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY: assets.ErrDirectoryNotEmpty,
	grantTemplateT: authz.ErrTemplateInUse,
}

// referenceExists is the law that an entity others refer to exists. A delete
// of an entity with referrers is refused against the delete. A reference to
// an entity that does not exist is refused against the referrer.
func referenceExists(v *View, k laws.Key) error {
	referrers := v.Holders(k)
	if len(referrers) == 0 || v.Exists(k.Type, k.A) {
		return nil
	}
	if c := v.Change(laws.Holder{Type: k.Type, ID: k.A}); c != nil {
		if err, ok := held[k.Type]; ok {
			return c.refuse(err)
		}
		if subject, ok := pinned[k.Type]; ok {
			return c.refuse(deployments.ReferenceInUseDetailErr(subject, v.pinDetails(k, referrers)))
		}
		uses := map[apigen.CoreEntityType]int{}
		for _, h := range referrers {
			uses[h.Type]++
		}
		return c.refuse(&InUseError{Uses: uses})
	}
	c := v.written(referrers)
	if c == nil {
		return fmt.Errorf("%v %d does not exist and %v refer to it, none of them written by this write", k.Type, k.A, referrers)
	}
	if err, ok := missingFrom[[2]apigen.CoreEntityType{c.Type, k.Type}]; ok {
		return c.refuse(err)
	}
	if err, ok := missing[k.Type]; ok {
		return c.refuse(err)
	}
	return c.refuse(fmt.Errorf("%v %d does not exist", k.Type, k.A))
}
