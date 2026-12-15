package state

import (
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

func (t ReferenceType) kind() apigen.AuthzEntityKind {
	switch t {
	case SecretReference:
		return kSecret
	case PlainValueReference:
		return kPlainValue
	case AssetReference:
		return kAsset
	}
	return kDeployment
}

func (t ReferenceType) notFound() error {
	var cause error = deployrules.NotFoundErr
	switch t {
	case SecretReference:
		cause = laws.ErrSecretNotFound
	case PlainValueReference:
		cause = laws.ErrValueNotFound
	case AssetReference:
		cause = laws.ErrAssetNotFound
	}
	return apigen.NoAccess(view, t.kind(), cause)
}

// referenceOf is the kind of reference that names an entity of type t.
func referenceOf(t apigen.CoreEntityType) ReferenceType {
	for _, r := range []ReferenceType{SecretReference, PlainValueReference, AssetReference} {
		if r.EntityType() == t {
			return r
		}
	}
	return DeploymentReference
}

// againstMove is the refusal of a move by a rule of its group. entities is
// the entities the rule names.
func againstMove(rule apigen.GroupRule, cause error, entities ...apigen.EntityRef) Refusal {
	return Refusal{Err: apigen.AgainstGroup(rule, cause), Entities: entities}
}

// outOfReach is the refusal of a move that would leave the entity out of
// the reach of referrers, which are in another space than the destination:
// the law of each kind of reference they hold to it.
func outOfReach(t ReferenceType, id uint64, referrers []*apigen.DeploymentRecord) []Refusal {
	var out []Refusal
	seen := map[apigen.Law]bool{}
	for _, record := range referrers {
		for _, r := range references(&record.Deployment.Spec, t) {
			if *r.id != id {
				continue
			}
			law := apigen.LawDeploymentPinnedValuesInReach
			switch {
			case t == DeploymentReference && r.env:
				law = apigen.LawDeploymentAddressRefsInReach
			case t == DeploymentReference:
				law = apigen.LawDeploymentMountSourcesInReach
			}
			if !seen[law] {
				seen[law] = true
				out = append(out, Refusal{Err: apigen.Breaks(law, MoveReferencesOutsideSpaceErr), Entities: DeploymentRefs(referrers)})
			}
		}
	}
	return out
}
