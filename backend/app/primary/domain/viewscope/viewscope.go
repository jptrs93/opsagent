// Package viewscope computes what a viewer takes of the state trees from
// the access rules. The rules it applies are in docs/engineering/api.md.
package viewscope

import (
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const (
	view        = apigen.AuthzVerb_AUTHZ_VERB_VIEW
	kSecret     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET
	kPlainValue = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE
	kAsset      = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET
	kNode       = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE
	kCluster    = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER
	kUser       = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER
	kAccess     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
	kDomain     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DOMAIN_POLICY
)

// Viewer is who a scope is for. A viewer that is not checked is allowed
// everything a user may be allowed: the primary runs with no access service
// in tests.
type Viewer struct {
	UserID    uint64
	Delegated bool
	Checked   bool
	Rules     *authz.Rules
}

// Admin reports whether the viewer is a cluster admin: the users who
// approve a locked user, see the invites and the recoveries, and take the
// counts of the trees and the frame of every block.
func (v Viewer) Admin() bool {
	if !v.Checked {
		return true
	}
	return v.UserID != 0 && v.Rules.IsAdmin(v.UserID, v.Delegated)
}

func (v Viewer) can(kind apigen.AuthzEntityKind, space uint64) bool {
	req := authz.RequestedAccess{Verb: view, SpaceID: space, EntityType: kind, Delegated: v.Delegated}
	if !authz.SystemSpaceAllows(req) {
		return false
	}
	if !v.Checked {
		return true
	}
	return v.UserID != 0 && v.Rules.HasAccess(v.UserID, req)
}

func (v Viewer) spaceVisible(space uint64) bool {
	if !v.Checked {
		return true
	}
	return v.UserID != 0 && v.Rules.SpaceVisible(v.UserID, space, v.Delegated)
}

func (v Viewer) deployments(space uint64) authz.IDSet {
	if !v.Checked {
		return authz.IDSet{AllBut: true}
	}
	if v.UserID == 0 {
		return authz.IDSet{}
	}
	return v.Rules.Deployments(v.UserID, view, space, v.Delegated)
}

func (v Viewer) selects(g *apigen.AuthzGrant) bool {
	return !v.Checked || authz.GrantSelects(g, v.UserID)
}

// spaces lists the spaces a scope states paths for: every space, the system
// space, which has no entity, and every space the core tree holds.
func spaces(trees *state.Trees) []uint64 {
	out := append([]uint64{0}, trees.Forest.Children(statetree.Spaces())...)
	for id := range trees.Spaces {
		out = append(out, id)
	}
	slices.Sort(out)
	return slices.Compact(out)
}

func policies(ix *state.Index) []apigen.NodeAccessPolicy {
	ids := make([]uint64, 0, len(ix.NodeAccessPolicies))
	for id := range ix.NodeAccessPolicies {
		ids = append(ids, id)
	}
	slices.Sort(ids)
	out := make([]apigen.NodeAccessPolicy, 0, len(ids))
	for _, id := range ids {
		out = append(out, *ix.NodeAccessPolicies[id])
	}
	return out
}

func (v Viewer) runSpaces(policies []apigen.NodeAccessPolicy, node uint64, all []uint64) []uint64 {
	out := []uint64{}
	for _, space := range nodeaccess.RunSpaces(policies, node, all) {
		if space != internaldeploy.SpaceID && v.spaceVisible(space) {
			out = append(out, space)
		}
	}
	return out
}

func entitySpaces(ix *state.Index) []uint64 {
	out := make([]uint64, 0, len(ix.Spaces))
	for id := range ix.Spaces {
		out = append(out, id)
	}
	slices.Sort(out)
	return out
}

func nodeIDs(ix *state.Index) []uint64 {
	out := make([]uint64, 0, len(ix.Nodes))
	for id := range ix.Nodes {
		out = append(out, id)
	}
	slices.Sort(out)
	return out
}

// NodeAccess lists each node the viewer sees with the spaces whose
// deployments it may run there.
func NodeAccess(trees *state.Trees, v Viewer) apigen.NodeAccessList {
	out := apigen.NodeAccessList{Items: []apigen.NodeAccess{}}
	all, rules := entitySpaces(&trees.Index), policies(&trees.Index)
	whole := v.can(kNode, 0)
	for _, node := range nodeIDs(&trees.Index) {
		run := v.runSpaces(rules, node, all)
		if whole || len(run) > 0 {
			out.Items = append(out.Items, apigen.NodeAccess{NodeID: node, RunDeploymentSpaces: run})
		}
	}
	return out
}

func peerSpace(ix *state.Index, peer *apigen.NetworkPolicyPeer) (uint64, bool) {
	switch target := peer.Target.Value; {
	case target.Space != nil:
		_, ok := ix.Spaces[target.Space.SpaceID]
		return target.Space.SpaceID, ok
	case target.Deployment != nil:
		facts, ok := ix.Deployments[target.Deployment.DeploymentID]
		return facts.Space, ok && facts.Live
	}
	return 0, false
}

func (v Viewer) policyVisible(ix *state.Index, policy *apigen.NetworkPolicy) bool {
	resolved := false
	for _, peer := range []*apigen.NetworkPolicyPeer{&policy.Destination, &policy.Source} {
		space, ok := peerSpace(ix, peer)
		if !ok {
			continue
		}
		resolved = true
		if v.spaceVisible(space) {
			return true
		}
	}
	return !resolved
}

// Compute is the scope of a viewer over the trees as they are.
func Compute(trees *state.Trees, v Viewer) *statetree.Scope {
	ix := &trees.Index
	s := statetree.NewScope()
	admin := v.Admin()
	if admin {
		s.Take(statetree.UserInvites())
		s.Take(statetree.UserRecoveries())
		s.Take(statetree.AllCounts(statetree.Core))
		s.Take(statetree.AllCounts(statetree.Reported))
	}
	if v.can(kCluster, 0) {
		s.Take(statetree.SystemConfig())
		s.Take(statetree.NixStoreResets())
	}
	if v.can(kDomain, 0) {
		s.Take(statetree.SpaceDomainPolicies())
	}
	s.Take(statetree.GrantTemplates())
	if v.can(kAccess, 0) {
		s.Take(statetree.NodeAccessPolicies())
		s.Take(statetree.Grants())
	} else {
		for id, g := range ix.Grants {
			if v.selects(g) {
				s.Take(statetree.Grant(id))
			}
		}
	}
	if v.can(kUser, 0) {
		s.Take(statetree.Users())
		if !admin {
			for id := range ix.LockedUsers {
				if id != v.UserID {
					s.Except(statetree.User(id))
				}
			}
		}
	} else if v.UserID != 0 {
		s.Take(statetree.User(v.UserID))
	}
	if v.can(kNode, 0) {
		s.Take(statetree.Nodes())
		s.Take(statetree.NodeStatuses())
	} else {
		all, rules := entitySpaces(ix), policies(ix)
		for id := range ix.Nodes {
			if len(v.runSpaces(rules, id, all)) > 0 {
				s.Take(statetree.Node(id))
				s.Take(statetree.NodeStatus(id))
			}
		}
	}
	held := map[uint64]authz.IDSet{}
	for _, space := range spaces(trees) {
		if v.spaceVisible(space) {
			s.Take(statetree.Space(space))
		}
		set := v.deployments(space)
		held[space] = set
		if set.AllBut {
			s.Take(statetree.Deployments(space))
			s.Take(statetree.ReportedSpace(space))
		}
		for _, id := range set.IDs {
			if facts, ok := ix.Deployments[id]; !ok || facts.Space != space {
				continue
			}
			if set.AllBut {
				s.Except(statetree.Deployment(space, id))
				s.Except(statetree.ReportedDeployment(space, id))
			} else {
				s.Take(statetree.Deployment(space, id))
				s.Take(statetree.ReportedDeployment(space, id))
			}
		}
		secrets, plain, assets := v.can(kSecret, space), v.can(kPlainValue, space), v.can(kAsset, space)
		if secrets {
			s.Take(statetree.Values(statetree.Secrets, space))
		}
		if plain {
			s.Take(statetree.Values(statetree.PlainValues, space))
		}
		if secrets || plain {
			s.Take(statetree.VaultDirectories(space))
		}
		if assets {
			s.Take(statetree.Values(statetree.Assets, space))
			s.Take(statetree.AssetDirectories(space))
		}
	}
	for id, facts := range ix.Deployments {
		if !facts.Live || !held[facts.Space].Has(id) {
			continue
		}
		for _, hostname := range facts.AcmeHostnames {
			s.Take(statetree.AcmeGroup(hostname))
		}
	}
	for id, policy := range ix.NetworkPolicies {
		if v.policyVisible(ix, policy) {
			s.Take(statetree.NetworkPolicy(id))
		}
	}
	if v.UserID != 0 {
		s.Take(statetree.SessionUser(v.UserID))
	}
	return s
}

// MayRescope reports whether a block can change the scope of a viewer: it
// writes an entity a scope is computed from.
func MayRescope(b *apigen.Block) bool {
	for m := range b.Mutations() {
		switch m.Type() {
		case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE,
			apigen.CoreEntityType_CORE_ENTITY_SPACE, apigen.CoreEntityType_CORE_ENTITY_NODE,
			apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY,
			apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, apigen.CoreEntityType_CORE_ENTITY_USER:
			return true
		}
	}
	return false
}
