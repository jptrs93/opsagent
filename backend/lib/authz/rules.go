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
	templates map[uint64]*apigen.AuthzGrantTemplate
	exact     map[uint64][]*apigen.AuthzGrant
	broad     []*apigen.AuthzGrant
}

// NewRules indexes the enabled grants by the users they select. It keeps the
// templates map and the grants as given.
func NewRules(templates map[uint64]*apigen.AuthzGrantTemplate, grants []*apigen.AuthzGrant) *Rules {
	r := &Rules{templates: templates, exact: make(map[uint64][]*apigen.AuthzGrant)}
	for _, g := range grants {
		if g.Disabled {
			continue
		}
		if g.Users.AllUsersExcluding.Present {
			r.broad = append(r.broad, g)
			continue
		}
		for _, userID := range g.Users.ExactUsers.Value.Values {
			r.exact[userID] = append(r.exact[userID], g)
		}
	}
	return r
}

func (r *Rules) each(userID uint64, visit func(*apigen.AuthzGrant) bool) bool {
	for _, g := range r.exact[userID] {
		if visit(g) {
			return true
		}
	}
	for _, g := range r.broad {
		if GrantSelects(g, userID) && visit(g) {
			return true
		}
	}
	return false
}

func (r *Rules) grantTouchesSpace(g *apigen.AuthzGrant, spaceID uint64, delegated bool) bool {
	if rule := g.Grant.Value.Rule; rule != nil {
		return allowTouchesSpace(rule.Effect, delegated) && spaceMatches(rule.Selector.Spaces, spaceID)
	}
	tg := g.Grant.Value.Template
	if tg == nil {
		return false
	}
	t := r.templates[tg.TemplateID]
	if t == nil {
		return false
	}
	for i := range t.Spec.Rules {
		rule := &t.Spec.Rules[i]
		if allowTouchesSpace(rule.Effect, delegated) && templateSpaceMatches(rule.Selector.Spaces, tg.Args, spaceID) {
			return true
		}
	}
	return false
}

func (r *Rules) grantMatches(g *apigen.AuthzGrant, req RequestedAccess, deny bool) bool {
	if rule := g.Grant.Value.Rule; rule != nil {
		return ruleMatches(rule, req, deny)
	}
	tg := g.Grant.Value.Template
	if tg == nil {
		return false
	}
	t := r.templates[tg.TemplateID]
	if t == nil {
		return false
	}
	for i := range t.Spec.Rules {
		if templateRuleMatches(&t.Spec.Rules[i], tg.Args, req, deny) {
			return true
		}
	}
	return false
}

func (r *Rules) HasAccess(userID uint64, req RequestedAccess) bool {
	if req.Verb == apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED || req.EntityType == apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED || !SystemSpaceAllows(req) {
		return false
	}
	// Denies never apply to access management, so a rule that locks the
	// cluster out stays removable.
	if req.EntityType != apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS {
		if r.each(userID, func(g *apigen.AuthzGrant) bool { return r.grantMatches(g, req, true) }) {
			return false
		}
	}
	return r.each(userID, func(g *apigen.AuthzGrant) bool { return r.grantMatches(g, req, false) })
}

// IsAdmin reports whether the user is a cluster admin.
func (r *Rules) IsAdmin(userID uint64, delegated bool) bool {
	req := AdminAccess
	req.Delegated = delegated
	return r.HasAccess(userID, req)
}

func (r *Rules) SpaceVisible(userID uint64, spaceID uint64, delegated bool) bool {
	if r.HasAccess(userID, RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_VIEW,
		SpaceID:    spaceID,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE,
		EntityID:   spaceID,
		Delegated:  delegated,
	}) {
		return true
	}
	return r.each(userID, func(g *apigen.AuthzGrant) bool { return r.grantTouchesSpace(g, spaceID, delegated) })
}

// IDSet is a set of ids in the two forms a rule can state: the listed ids
// alone, or every id but the listed ones.
type IDSet struct {
	AllBut bool
	IDs    []uint64
}

func (s IDSet) Empty() bool { return !s.AllBut && len(s.IDs) == 0 }

func (s IDSet) Has(id uint64) bool { return slices.Contains(s.IDs, id) != s.AllBut }

func appendRefs(ids []uint64, refs []apigen.AuthzEntityRef) []uint64 {
	for _, ref := range refs {
		if _, id, ok := EntityRefTarget(ref); ok {
			ids = append(ids, id)
		}
	}
	return ids
}

func appendSelectorRefs(ids []uint64, sel apigen.AuthzEntityRefSelector) []uint64 {
	return appendRefs(appendRefs(ids, sel.ExactEntityRefs.Value.Values), sel.AllEntityRefsExcluding.Value.Values)
}

// namedDeployments lists every deployment a grant of the user names, in a
// rule, in a template argument or in a rule of its template.
func (r *Rules) namedDeployments(userID uint64) []uint64 {
	var ids []uint64
	r.each(userID, func(g *apigen.AuthzGrant) bool {
		if rule := g.Grant.Value.Rule; rule != nil {
			ids = appendSelectorRefs(ids, rule.Selector.EntityRefs)
		}
		if tg := g.Grant.Value.Template; tg != nil {
			for _, b := range tg.Args {
				if b.Values.Value.EntityRefs != nil {
					ids = appendRefs(ids, b.Values.Value.EntityRefs.Values)
				}
			}
			if t := r.templates[tg.TemplateID]; t != nil {
				for i := range t.Spec.Rules {
					if sel := t.Spec.Rules[i].Selector.EntityRefs.Value.Selector; sel != nil {
						ids = appendSelectorRefs(ids, *sel)
					}
				}
			}
		}
		return false
	})
	slices.Sort(ids)
	return slices.Compact(ids)
}

// Deployments is the set of deployments of a space the user holds verb on.
// A rule names single deployments and no other entity, so a deployment no
// rule names is decided as every other one: HasAccess is asked once for
// those and once for each named deployment.
func (r *Rules) Deployments(userID uint64, verb apigen.AuthzVerb, spaceID uint64, delegated bool) IDSet {
	req := RequestedAccess{Verb: verb, SpaceID: spaceID, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, Delegated: delegated}
	out := IDSet{AllBut: r.HasAccess(userID, req)}
	for _, id := range r.namedDeployments(userID) {
		req.EntityID = id
		if r.HasAccess(userID, req) != out.AllBut {
			out.IDs = append(out.IDs, id)
		}
	}
	return out
}
