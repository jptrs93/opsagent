package state

import (
	"errors"
	"fmt"
	"sort"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/netpolicy"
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
		{Kind: laws.VaultKey, Check: each(unique(func(laws.Key) error { return laws.ErrValueAlreadyExists }))},
		{Kind: laws.AssetKey, Check: each(unique(func(laws.Key) error { return laws.ErrAssetAlreadyExists }))},
		{Kind: laws.DeploymentIdentity, Check: each(unique(func(laws.Key) error { return deployrules.DuplicateErr }))},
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

// unique is the law that a key has one holder. It is refused against every
// mutation of the write that takes the key, each with the law that it and
// another holder of the key break.
func unique(taken func(laws.Key) error) func(v *View, k laws.Key) error {
	return func(v *View, k laws.Key) error {
		holders := v.Holders(k)
		if len(holders) < 2 {
			return nil
		}
		refusal := &OperationError{}
		for _, h := range holders {
			c := v.changes[h]
			if c == nil || c.After == nil {
				continue
			}
			other := holders[0]
			if other == h {
				other = holders[1]
			}
			law, at := uniqueLaw(k.Kind, h.Type, other.Type)
			refusal.Refusals = append(refusal.Refusals, Refusal{Err: apigen.Breaks(law, taken(k), at), Index: c.Index, Type: c.Type})
		}
		if len(refusal.Refusals) == 0 {
			return fmt.Errorf("the key %v has the holders %v, none of them written by this write", k, holders)
		}
		sort.Slice(refusal.Refusals, func(i, j int) bool { return refusal.Refusals[i].Index < refusal.Refusals[j].Index })
		return refusal
	}
}

// keyAt is the place of the field that a unique law of a type is over.
var keyAt = map[apigen.CoreEntityType]apigen.At{
	apigen.CoreEntityType_CORE_ENTITY_SPACE: apigen.At{}.F(2),
	spaceDomainPolicyT:                      apigen.At{}.F(2),
	nodeAccessPolicyT:                       apigen.At{}.F(2),
	nodeProfileT:                            apigen.At{}.F(2),
	serviceAccountT:                         apigen.At{}.F(2),
	nodeT:                                   apigen.At{}.F(4).F(1),
	grantT:                                  apigen.At{}.F(2),
	grantTemplateT:                          apigen.At{}.F(2),
	userT:                                   apigen.At{}.F(2),
	deploymentT:                             apigen.At{}.F(2),
	secretT:                                 apigen.At{}.F(2).F(1),
	plainValueT:                             apigen.At{}.F(2).F(1),
	vaultDirectoryT:                         apigen.At{}.F(3),
	assetT:                                  apigen.At{}.F(2).F(1),
	assetDirectoryT:                         apigen.At{}.F(3),
}

var nameLaw = map[apigen.CoreEntityType]apigen.Law{
	apigen.CoreEntityType_CORE_ENTITY_SPACE: apigen.LawSpaceSpaceName,
	spaceDomainPolicyT:                      apigen.LawSpaceDomainPolicyDomainPolicyName,
	nodeAccessPolicyT:                       apigen.LawNodeAccessPolicyNodeAccessPolicyName,
	nodeProfileT:                            apigen.LawNodeProfileNodeProfileName,
	serviceAccountT:                         apigen.LawServiceAccountServiceAccountName,
	nodeT:                                   apigen.LawNodeNodeName,
	grantT:                                  apigen.LawAuthzGrantAuthzGrantName,
	grantTemplateT:                          apigen.LawAuthzGrantTemplateAuthzTemplateName,
	userT:                                   apigen.LawUserUserName,
}

// siblingLaw is the law that two holders of one key of a directory break: a
// law of the type when both are of it, and the law of the pair otherwise.
var siblingLaw = map[[2]apigen.CoreEntityType]apigen.Law{
	{secretT, secretT}:                 apigen.LawSecretSecretSiblingKey,
	{plainValueT, plainValueT}:         apigen.LawPlainValuePlainValueSiblingKey,
	{vaultDirectoryT, vaultDirectoryT}: apigen.LawVaultDirectoryVaultDirectorySiblingKey,
	{secretT, plainValueT}:             apigen.LawFilesystemKeysSecretPlainValueKeys,
	{secretT, vaultDirectoryT}:         apigen.LawFilesystemKeysSecretDirectoryKeys,
	{plainValueT, vaultDirectoryT}:     apigen.LawFilesystemKeysPlainValueDirectoryKeys,
	{assetT, assetT}:                   apigen.LawAssetAssetSiblingKey,
	{assetDirectoryT, assetDirectoryT}: apigen.LawAssetDirectoryAssetDirectorySiblingKey,
	{assetT, assetDirectoryT}:          apigen.LawAssetNamesAssetDirectoryKeys,
}

// uniqueLaw is the law that the holder of a key breaks with another holder
// of it, and the place of the key in the holder.
func uniqueLaw(kind laws.Kind, holder, other apigen.CoreEntityType) (apigen.Law, apigen.At) {
	at := keyAt[holder]
	switch kind {
	case laws.Name:
		return nameLaw[holder], at
	case laws.DeploymentIdentity:
		return apigen.LawDeploymentAndSchedulingDeploymentIdentity, at
	}
	if law, ok := siblingLaw[[2]apigen.CoreEntityType{holder, other}]; ok {
		return law, at
	}
	return siblingLaw[[2]apigen.CoreEntityType{other, holder}], at
}

var nameTaken = map[apigen.CoreEntityType]error{
	apigen.CoreEntityType_CORE_ENTITY_SPACE: ErrSpaceNameTaken,
	spaceDomainPolicyT:                      laws.SpaceDomainPolicyDuplicateNameErr,
	nodeAccessPolicyT:                       laws.NodeAccessPolicyDuplicateNameErr,
	nodeProfileT:                            laws.NodeProfileDuplicateNameErr,
	serviceAccountT:                         laws.ServiceAccountDuplicateNameErr,
	nodeT:                                   laws.ErrDuplicateNodeName,
	grantT:                                  authz.ErrGrantNameTaken,
	grantTemplateT:                          authz.ErrNameTaken,
	userT:                                   laws.ErrUserNameTaken,
}

// missing is the refusal of a reference to an entity that does not exist,
// by the type referred to. missingFrom states the refusals a referrer type
// has of its own.
var missing = map[apigen.CoreEntityType]error{
	apigen.CoreEntityType_CORE_ENTITY_SPACE:           laws.ErrSpaceNotFound,
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY: laws.ErrVaultDirectoryNotFound,
	apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY: laws.ErrAssetDirectoryNotFound,
	grantTemplateT:  authz.ErrNotFound,
	nodeProfileT:    laws.NodeProfileNotFoundErr,
	serviceAccountT: laws.ServiceAccountNotFoundErr,
}

var missingFrom = map[[2]apigen.CoreEntityType]error{
	{spaceDomainPolicyT, apigen.CoreEntityType_CORE_ENTITY_SPACE}: laws.SpaceDomainPolicySpaceNotFoundErr,
	{nodeAccessPolicyT, apigen.CoreEntityType_CORE_ENTITY_SPACE}:  laws.NodeAccessPolicySpaceNotFoundErr,
	{nodeAccessPolicyT, apigen.CoreEntityType_CORE_ENTITY_NODE}:   laws.NodeAccessPolicyNodeNotFoundErr,
	{networkPolicyT, apigen.CoreEntityType_CORE_ENTITY_SPACE}:     netpolicy.PeerNotFoundErr,
}

var held = map[apigen.CoreEntityType]error{
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY: laws.ErrVaultDirectoryNotEmpty,
	apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY: laws.ErrAssetDirectoryNotEmpty,
	grantTemplateT:  authz.ErrTemplateInUse,
	nodeProfileT:    laws.NodeProfileInUseErr,
	serviceAccountT: laws.ServiceAccountInUseErr,
}

// referenceExists is the law that an entity others refer to exists. A delete
// of an entity with referrers is refused against the delete, as the law of
// each kind of reference that would name nothing. A reference to an entity
// that does not exist is refused against the referrer as an entity its
// author cannot see, with the place of the reference.
func referenceExists(v *View, k laws.Key) error {
	referrers := v.Holders(k)
	if len(referrers) == 0 || v.Exists(k.Type, k.A) {
		return nil
	}
	if c := v.Change(laws.Holder{Type: k.Type, ID: k.A}); c != nil {
		if err, ok := held[k.Type]; ok {
			return v.stillNamed(c, k, referrers, err)
		}
		if subject, ok := pinned[k.Type]; ok {
			return v.stillNamed(c, k, referrers, deployrules.ReferenceInUseDetailErr(subject, v.pinDetails(k, referrers)))
		}
		uses := map[apigen.CoreEntityType]int{}
		for _, h := range referrers {
			uses[h.Type]++
		}
		return v.stillNamed(c, k, referrers, &InUseError{Uses: uses})
	}
	c := v.written(referrers)
	if c == nil {
		return fmt.Errorf("%v %d does not exist and %v refer to it, none of them written by this write", k.Type, k.A, referrers)
	}
	cause := fmt.Errorf("%v %d does not exist", k.Type, k.A)
	if err, ok := missingFrom[[2]apigen.CoreEntityType{c.Type, k.Type}]; ok {
		cause = err
	} else if err, ok := missing[k.Type]; ok {
		cause = err
	}
	var at []apigen.At
	for _, r := range c.After.References() {
		if r.Type == k.Type && r.ID == k.A {
			at = append(at, r.At)
		}
	}
	return c.refuse(apigen.NoAccess(view, kindOf[k.Type], cause, at...))
}

// stillNamed refuses the delete c of the entity of k, which referrers name:
// one refusal for each law of a reference that the delete would break.
func (v *View) stillNamed(c *Change, k laws.Key, referrers []laws.Holder, cause error) *OperationError {
	refusal := &OperationError{}
	seen := map[apigen.Law]bool{}
	for _, h := range referrers {
		e := v.Entity(h.Type, h.ID)
		if e == nil {
			continue
		}
		for _, r := range e.References() {
			if r.Type == k.Type && r.ID == k.A && !seen[r.Law] {
				seen[r.Law] = true
				refusal.Refusals = append(refusal.Refusals, Refusal{Err: apigen.Breaks(r.Law, cause), Index: c.Index, Type: c.Type})
			}
		}
	}
	if len(refusal.Refusals) == 0 {
		return c.refuse(cause)
	}
	return refusal
}

// kindOf is the kind of entity a permission names for an entity type.
var kindOf = map[apigen.CoreEntityType]apigen.AuthzEntityKind{
	apigen.CoreEntityType_CORE_ENTITY_SPACE: kSpace,
	deploymentT:                             kDeployment,
	secretT:                                 kSecret,
	plainValueT:                             kPlainValue,
	assetT:                                  kAsset,
	vaultDirectoryT:                         kPlainValue,
	assetDirectoryT:                         kAsset,
	nodeT:                                   apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE,
	grantT:                                  kAccess,
	grantTemplateT:                          kAccess,
	spaceDomainPolicyT:                      kDomain,
	nodeProfileT:                            kCluster,
	serviceAccountT:                         kServiceAccount,
	apigen.CoreEntityType_CORE_ENTITY_USER:  apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER,
}
