// Package viewscope computes what a viewer takes of the state trees from
// the access rules. The rules it applies are in docs/engineering/api.md.
package viewscope

import (
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const (
	view        = apigen.AuthzVerb_AUTHZ_VERB_VIEW
	create      = apigen.AuthzVerb_AUTHZ_VERB_CREATE
	kSecret     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET
	kPlainValue = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE
	kAsset      = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET
	kNode       = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE
	kCluster    = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER
	kUser       = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER
	kAccess     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
	kDomain     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE_DOMAIN_POLICY
)

// Viewer is who a scope is for. A viewer that is not checked is allowed
// everything a user may be allowed: the primary runs with no access service
// in tests.
type Viewer struct {
	// Who is the user or the service account of the request. Its id is 0
	// for a request of neither.
	Who       authz.Principal
	Delegated bool
	Checked   bool
	Rules     *authz.Rules
}

// ClusterVisible grants the stream counts, log size and frame of each block.
func (v Viewer) ClusterVisible() bool { return v.can(kCluster, 0) }

// Admin controls approval and recovery for users with access.write.
func (v Viewer) Admin() bool {
	if !v.Checked {
		return true
	}
	return v.user() != 0 && v.Rules.IsAdmin(v.Who, v.Delegated)
}

func (v Viewer) can(kind apigen.AuthzEntityKind, space uint64) bool {
	return v.may(view, kind, space)
}

func (v Viewer) may(verb apigen.AuthzVerb, kind apigen.AuthzEntityKind, space uint64) bool {
	req := authz.RequestedAccess{Verb: verb, SpaceID: space, EntityType: kind, Delegated: v.Delegated}
	if !v.Checked {
		return authz.SystemSpaceAllows(req)
	}
	return v.Who.ID != 0 && v.Rules.HasAccess(v.Who, req)
}

func (v Viewer) spaceVisible(space uint64) bool {
	if !v.Checked {
		return true
	}
	return v.Who.ID != 0 && v.Rules.SpaceVisible(v.Who, space, v.Delegated)
}

func (v Viewer) deployments(space uint64) authz.IDSet {
	if !v.Checked {
		return authz.IDSet{AllBut: true}
	}
	if v.Who.ID == 0 {
		return authz.IDSet{}
	}
	return v.Rules.Deployments(v.Who, view, space, v.Delegated)
}

func (v Viewer) serviceAccounts() authz.IDSet {
	if !v.Checked {
		return authz.IDSet{AllBut: true}
	}
	if v.Who.ID == 0 {
		return authz.IDSet{}
	}
	return v.Rules.ServiceAccounts(v.Who, view, v.Delegated)
}

// user is the id of the user of the viewer, and 0 for a viewer that is not
// one.
func (v Viewer) user() uint64 {
	if v.Who.Account {
		return 0
	}
	return v.Who.ID
}

func (v Viewer) selects(g *apigen.AuthzGrant) bool {
	return !v.Checked || v.Rules.Selects(g, v.Who)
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
		if v.spaceVisible(space) {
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

// Compute is the scope of a viewer over the trees as they are.
func Compute(trees *state.Trees, v Viewer) *statetree.Scope {
	ix := &trees.Index
	s := statetree.NewScope()
	admin := v.Admin()
	if admin {
		s.Take(statetree.UserInvites())
		s.Take(statetree.UserRecoveries())
	}
	if v.ClusterVisible() {
		s.Take(statetree.AllCounts(statetree.Core))
		s.Take(statetree.AllCounts(statetree.Reported))
		s.Take(statetree.SystemConfig())
		s.Take(statetree.NixStoreResets())
		s.Take(statetree.NodeProfiles())
	}
	if v.can(kDomain, 0) {
		s.Take(statetree.SpaceDomainPolicies())
	}
	s.Take(statetree.GrantTemplates())
	if v.can(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE_ACCESS_POLICY, 0) {
		s.Take(statetree.NodeAccessPolicies())
	}
	if v.can(kAccess, 0) {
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
				s.Except(statetree.User(id))
			}
		}
	} else if v.user() != 0 {
		s.Take(statetree.User(v.user()))
	}
	accounts := v.serviceAccounts()
	if accounts.AllBut {
		s.Take(statetree.ServiceAccounts())
	}
	for _, id := range accounts.IDs {
		if accounts.AllBut {
			s.Except(statetree.ServiceAccount(id))
		} else {
			s.Take(statetree.ServiceAccount(id))
		}
	}
	if v.can(kNode, 0) {
		s.Take(statetree.Nodes())
		s.Take(statetree.NodeObservedStatuses())
		s.Take(statetree.NodeReportedStatuses())
		if v.may(create, kNode, 0) {
			s.Take(statetree.NodeInvites())
		}
	} else {
		all, rules := entitySpaces(ix), policies(ix)
		for id := range ix.Nodes {
			if len(v.runSpaces(rules, id, all)) > 0 {
				s.Take(statetree.Node(id))
				s.Take(statetree.NodeObservedStatus(id))
				s.Take(statetree.NodeReportedStatus(id))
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
	if v.can(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NETWORK_POLICY, 0) {
		for id := range ix.NetworkPolicies {
			s.Take(statetree.NetworkPolicy(id))
		}
	}
	if v.user() != 0 && !v.Delegated {
		s.Take(statetree.SessionUser(v.user()))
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
