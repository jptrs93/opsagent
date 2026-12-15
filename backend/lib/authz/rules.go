package authz

import (
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// Rules is the grants and the templates of one moment, with no lock. The
// Service evaluates a request against its own under its lock, and a stream
// scope evaluates against the one it builds from the core state tree, so
// both decide with the same matchers.
type Rules struct {
	permissions      map[*apigen.AuthzGrant][]permission
	deploymentSpaces map[uint64]uint64
	exact            map[Principal][]*apigen.AuthzGrant
	broad            []*apigen.AuthzGrant
	approved         map[uint64]struct{}
}

// NewRules indexes the enabled grants by the users and the service accounts
// they select. A grant for every user selects the approved users. It keeps
// the maps and the grants as given.
func NewRules(templates map[uint64]*apigen.AuthzGrantTemplate, grants []*apigen.AuthzGrant, approved map[uint64]struct{}) *Rules {
	r := &Rules{permissions: make(map[*apigen.AuthzGrant][]permission), exact: make(map[Principal][]*apigen.AuthzGrant), approved: approved}
	for _, g := range grants {
		if g.Disabled {
			continue
		}
		r.permissions[g] = expand(g, templates)
		if g.Users.AllUsersExcluding.Present {
			r.broad = append(r.broad, g)
			continue
		}
		for _, id := range g.Users.ExactUsers.Value.Values {
			r.exact[User(id)] = append(r.exact[User(id)], g)
		}
		for _, id := range g.Users.ExactServiceAccounts.Value.Values {
			r.exact[ServiceAccount(id)] = append(r.exact[ServiceAccount(id)], g)
		}
	}
	return r
}

func (r *Rules) each(p Principal, visit func(*apigen.AuthzGrant) bool) bool {
	for _, g := range r.exact[p] {
		if visit(g) {
			return true
		}
	}
	if p.Account {
		return false
	}
	for _, g := range r.broad {
		if r.Selects(g, p) && visit(g) {
			return true
		}
	}
	return false
}

// Selects reports whether the grant applies to p. A grant for every user
// applies to the approved users it does not leave out.
func (r *Rules) Selects(g *apigen.AuthzGrant, p Principal) bool {
	if !p.Account && g.Users.AllUsersExcluding.Present {
		if _, approved := r.approved[p.ID]; !approved {
			return false
		}
	}
	return GrantSelects(g, p)
}

// LocateDeployments records the space of each exact deployment when the
// rules are built under the state lock. A deployment keeps its space for life.
func (r *Rules) LocateDeployments(space func(uint64) uint64) {
	r.deploymentSpaces = map[uint64]uint64{}
	for _, permissions := range r.permissions {
		for _, entry := range permissions {
			if entry.kind == apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT {
				for _, id := range entry.ids {
					r.deploymentSpaces[id] = space(id)
				}
			}
		}
	}
}

func (r *Rules) grantMatches(g *apigen.AuthzGrant, req RequestedAccess, deny bool) bool {
	for _, entry := range r.permissions[g] {
		if entry.kind == req.EntityType && entry.verb == req.Verb && entry.deny == deny && entry.applies(req.Delegated) && entry.covers(req) {
			return true
		}
	}
	return false
}
func (r *Rules) HasAccess(p Principal, req RequestedAccess) bool {
	if req.Verb == apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED || req.EntityType == apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED || !SystemSpaceAllows(req) {
		return false
	}
	req.Verb = Permission(req.Verb, req.EntityType)
	// A Go system secret is stored with space 0. Only cluster permissions apply.
	if req.EntityType == apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET && req.SpaceID == 0 {
		req.EntityType = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER
		switch req.Verb {
		case apigen.AuthzVerb_AUTHZ_VERB_VIEW:
		case apigen.AuthzVerb_AUTHZ_VERB_REVEAL, apigen.AuthzVerb_AUTHZ_VERB_WRITE, apigen.AuthzVerb_AUTHZ_VERB_DELETE:
			req.Verb = apigen.AuthzVerb_AUTHZ_VERB_CONFIGURE
		default:
			return false
		}
	}
	// Denies never apply to access management, so a rule that locks the
	// cluster out stays removable.
	if req.EntityType != apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS {
		if r.each(p, func(g *apigen.AuthzGrant) bool { return r.grantMatches(g, req, true) }) {
			return false
		}
	}
	return ownAccount(p, req) || r.each(p, func(g *apigen.AuthzGrant) bool { return r.grantMatches(g, req, false) })
}

// ownAccount is what a service account holds on itself with no grant: it
// sees itself, and it writes a deployment that runs as itself. A deny that
// selects the account takes either away.
func ownAccount(p Principal, req RequestedAccess) bool {
	return p.Account && req.EntityType == apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT && req.EntityID == p.ID &&
		(req.Verb == apigen.AuthzVerb_AUTHZ_VERB_VIEW || req.Verb == apigen.AuthzVerb_AUTHZ_VERB_RUN_AS)
}

// IsAdmin reports whether p is a cluster admin.
func (r *Rules) IsAdmin(p Principal, delegated bool) bool {
	req := AdminAccess
	req.Delegated = delegated
	return !p.Account && r.HasAccess(p, req)
}

func (r *Rules) SpaceVisible(p Principal, spaceID uint64, delegated bool) bool {
	if spaceID == 0 {
		return r.HasAccess(p, RequestedAccess{EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER, Verb: apigen.AuthzVerb_AUTHZ_VERB_VIEW, Delegated: delegated})
	}
	if r.HasAccess(p, RequestedAccess{EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE, Verb: apigen.AuthzVerb_AUTHZ_VERB_MANAGE, Delegated: delegated}) {
		return true
	}
	return r.each(p, func(g *apigen.AuthzGrant) bool {
		for _, entry := range r.permissions[g] {
			if entry.deny || !entry.applies(delegated) {
				continue
			}
			req := RequestedAccess{Verb: entry.verb, EntityType: entry.kind, SpaceID: spaceID, Delegated: delegated}
			if entry.spaces != nil && entry.covers(req) && r.HasAccess(p, req) {
				return true
			}
			if entry.kind == apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT {
				for _, id := range entry.ids {
					req.EntityID = id
					if r.deploymentSpaces[id] == spaceID && r.HasAccess(p, req) {
						return true
					}
				}
			}
		}
		return false
	})
}

// IDSet is a set of ids in the two forms a rule can state: the listed ids
// alone, or every id but the listed ones.
type IDSet struct {
	AllBut bool
	IDs    []uint64
}

func (s IDSet) Empty() bool { return !s.AllBut && len(s.IDs) == 0 }

func (s IDSet) Has(id uint64) bool { return slices.Contains(s.IDs, id) != s.AllBut }

// named lists every entity of a kind that a grant of p names, in a rule, in
// a template argument or in a rule of its template. A service account names
// itself.
func (r *Rules) named(p Principal, kind apigen.AuthzEntityKind) []uint64 {
	var ids []uint64
	if p.Account && kind == apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT {
		ids = append(ids, p.ID)
	}
	r.each(p, func(g *apigen.AuthzGrant) bool {
		for _, entry := range r.permissions[g] {
			if entry.kind == kind {
				ids = append(ids, entry.ids...)
			}
		}
		return false
	})
	slices.Sort(ids)
	return slices.Compact(ids)
}

// entities is the set of entities of a kind in a space that p holds verb
// on. A rule names single entities, so an entity no rule names is decided
// as every other one: HasAccess is asked once for those and once for each
// named entity.
func (r *Rules) entities(p Principal, req RequestedAccess) IDSet {
	out := IDSet{AllBut: r.HasAccess(p, req)}
	for _, id := range r.named(p, req.EntityType) {
		if req.EntityType == apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT && r.deploymentSpaces != nil && r.deploymentSpaces[id] != req.SpaceID {
			continue
		}
		req.EntityID = id
		if r.HasAccess(p, req) != out.AllBut {
			out.IDs = append(out.IDs, id)
		}
	}
	return out
}

// Deployments is the set of deployments of a space p holds verb on.
func (r *Rules) Deployments(p Principal, verb apigen.AuthzVerb, spaceID uint64, delegated bool) IDSet {
	return r.entities(p, RequestedAccess{Verb: verb, SpaceID: spaceID, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, Delegated: delegated})
}

// ServiceAccounts is the set of service accounts p holds verb on.
func (r *Rules) ServiceAccounts(p Principal, verb apigen.AuthzVerb, delegated bool) IDSet {
	return r.entities(p, RequestedAccess{Verb: verb, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT, Delegated: delegated})
}
