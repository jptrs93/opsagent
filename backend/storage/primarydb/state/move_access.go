package state

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/netpolicy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var MoveDeleteDeniedErr = apigen.NewApiErr("A move needs the delete permission on the object it moves", "move_delete_denied", http.StatusForbidden)
var MoveCreateDeniedErr = apigen.NewApiErr("A move needs the create permission in the destination space", "move_create_denied", http.StatusForbidden)
var MoveHostAccessDeniedErr = apigen.NewApiErr("A move needs the host permissions of the deployment in the destination space", "move_host_access_denied", http.StatusForbidden)
var MoveReferrerUpdateDeniedErr = apigen.NewApiErr("A move needs the update permission on every deployment and network policy it rewrites", "move_referrer_update_denied", http.StatusForbidden)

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

// moved is the object of a move as its permissions read it: where it is,
// where it goes, and for a deployment the spec whose host permissions it
// needs in the destination.
type moved struct {
	kind      apigen.AuthzEntityKind
	id        uint64
	spaceID   uint64
	destSpace uint64
	spec      *apigen.DeploymentSpec
}

// moveAccessRefusals is the three permissions of a move: delete on the
// object, create in the destination and update on every referrer. policies
// is the network policies the move rewrites that its author may not update.
func moveAccessRefusals(a Access, m moved, referrers []*apigen.DeploymentRecord, policies []uint64) []Refusal {
	var out []Refusal
	if !a.Can(remove, m.kind, m.spaceID, m.id) {
		out = append(out, Refusal{Err: apigen.NoAccess(remove, m.kind, MoveDeleteDeniedErr)})
	}
	if !a.Can(create, m.kind, m.destSpace, 0) {
		out = append(out, Refusal{Err: apigen.NoAccess(create, m.kind, MoveCreateDeniedErr)})
	} else if m.spec != nil {
		if err := SpecAccess(a, nil, m.spec, m.destSpace, 0); err != nil {
			e := MoveHostAccessDeniedErr
			var denied *Denied
			if errors.As(err, &denied) {
				e.DisplayErr = denied.Detail
			}
			out = append(out, Refusal{Err: apigen.NoAccess(create, m.kind, e)})
		}
	}
	var denied []apigen.EntityRef
	for _, record := range referrers {
		dep := &record.Deployment
		if !a.Can(update, kDeployment, dep.SpaceID, dep.ID) || SpecAccess(a, &dep.Spec, nil, dep.SpaceID, dep.ID) != nil {
			denied = append(denied, deploymentRef(dep.ID))
		}
	}
	for _, id := range policies {
		denied = append(denied, policyRef(id))
	}
	if len(denied) > 0 {
		out = append(out, Refusal{Err: apigen.NoAccess(update, kDeployment, MoveReferrerUpdateDeniedErr), Entities: denied})
	}
	return out
}

// movedPolicyUpdatable is the permission of the update a move makes of a
// network policy: the policy as it is, and the policy the move leaves, whose
// peer that named the moved deployment resolves to the destination space. v
// is the state before the move, and left the state it would leave. A policy
// the move leaves with a peer that does not resolve is refused by the rules
// of the policy.
func movedPolicyUpdatable(v, left *View, a Access, prev, next *apigen.NetworkPolicy) bool {
	if networkPolicyHeld(v, a, prev) != nil {
		return false
	}
	source, destination, err := networkPolicyContent(left, next)
	if err != nil {
		return true
	}
	return entityAccess(a, update, kSpace, destination, destination, netpolicy.PeerNotFoundErr) == nil && a.SpaceVisible(source)
}

// leaving is the state a move of a deployment would leave, as the rules of
// a network policy read it: the clone in place of the source.
func (v *View) leaving(sourceID uint64, clone *apigen.Deployment) *View {
	left := *v
	left.changes = map[laws.Holder]*Change{
		holderOf(deploymentT, sourceID): {Type: deploymentT, Kind: pq.Delete, ID: sourceID},
		holderOf(deploymentT, clone.ID): {Type: deploymentT, Kind: pq.Create, ID: clone.ID, After: &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: clone}}},
	}
	return &left
}
