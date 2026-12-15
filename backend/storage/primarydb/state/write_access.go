package state

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	grantT         = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT
	grantTemplateT = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE
	userT          = apigen.CoreEntityType_CORE_ENTITY_USER

	kUser = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER
)

// Access answers whether the author of a write holds a verb on a kind of
// entity in a space.
type Access interface {
	Can(verb apigen.AuthzVerb, kind apigen.AuthzEntityKind, spaceID, entityID uint64) bool
	// SpaceVisible reports whether the author sees that the space exists.
	SpaceVisible(spaceID uint64) bool
	// NodeVisible reports whether the author sees the node: by a grant, or
	// because the node may run a space the author sees.
	NodeVisible(nodeID uint64) bool
}

// ErrAuthor refuses an operation of an author that does not write its
// operation group. A user, a service account and the node of the primary
// write the groups of the public write. A node writes the groups of a node (nodeAccessOf). The
// root key, an invite and a recovery write none.
var ErrAuthor = fmt.Errorf("%w: this author does not write this operation group", ErrDenied)

// RulesFor resolves exact deployment scopes while the state lock is held.
func RulesFor(trees *Trees, held authz.Held) *authz.Rules {
	rules := held.Rules()
	rules.LocateDeployments(func(id uint64) uint64 { return trees.Deployments[id].Space })
	return rules
}

// HeldBy shares the trees' maps. The caller holds the state lock.
func HeldBy(trees *Trees) authz.Held {
	return authz.Held{Templates: trees.Templates, Grants: trees.Grants, Approved: trees.Approved}
}

// Recovery can lock a user between authentication and execution. Both
// submitted operations and handler-built writes check under the writer lock.
func (t *Trees) authorLocked(author apigen.Author) bool {
	if author.Kind != apigen.AuthorKind_AUTHOR_KIND_USER {
		return false
	}
	_, locked := t.LockedUsers[author.ID]
	return locked
}

// accessOf is the access of the author of an operation, read from the state
// before the operation. A user holds what its grants give, and less in an
// agent session where a grant says so. A service account holds what the
// grants that select it give. The node of the primary holds every
// permission: the primary writes as it of its own accord.
func (s *Engine) accessOf(v *View, author apigen.Author) (Access, error) {
	switch author.Kind {
	case apigen.AuthorKind_AUTHOR_KIND_NODE:
		if author.ID == s.self {
			return everyPermission{}, nil
		}
	case apigen.AuthorKind_AUTHOR_KIND_USER, apigen.AuthorKind_AUTHOR_KIND_SERVICE_ACCOUNT:
		if s.rules == nil || s.rulesGen != v.trees.AccessGen {
			s.rules, s.rulesGen = RulesFor(v.trees, HeldBy(v.trees).With(nil, nil)), v.trees.AccessGen
		}
		who := authz.User(author.ID)
		if author.Kind == apigen.AuthorKind_AUTHOR_KIND_SERVICE_ACCOUNT {
			who = authz.ServiceAccount(author.ID)
		}
		delegated := author.Session.Present && author.Session.Value.Value.AgentSession != nil
		return &grantedAccess{v: v, rules: s.rules, who: who, delegated: delegated}, nil
	}
	return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
}

type everyPermission struct{}

func (everyPermission) Can(apigen.AuthzVerb, apigen.AuthzEntityKind, uint64, uint64) bool {
	return true
}
func (everyPermission) SpaceVisible(uint64) bool { return true }
func (everyPermission) NodeVisible(uint64) bool  { return true }

// grantedAccess is what the grants give a user or a service account.
type grantedAccess struct {
	v         *View
	rules     *authz.Rules
	who       authz.Principal
	delegated bool
}

func (a *grantedAccess) Can(verb apigen.AuthzVerb, kind apigen.AuthzEntityKind, spaceID, entityID uint64) bool {
	req := authz.RequestedAccess{Verb: verb, SpaceID: spaceID, EntityType: kind, EntityID: entityID, Delegated: a.delegated}
	return a.rules.HasAccess(a.who, req)
}

func (a *grantedAccess) SpaceVisible(spaceID uint64) bool {
	return a.rules.SpaceVisible(a.who, spaceID, a.delegated)
}

func (a *grantedAccess) NodeVisible(nodeID uint64) bool {
	if a.Can(view, kNode, 0, nodeID) {
		return true
	}
	policies, err := a.v.q.NodeAccessPolicyValues(a.v.ctx)
	if err != nil {
		panic(fmt.Sprintf("NodeAccessPolicyValues: %v", err))
	}
	rows, err := a.v.q.ListSpaces(a.v.ctx)
	if err != nil {
		panic(fmt.Sprintf("ListSpaces: %v", err))
	}
	spaces := make([]uint64, 0, len(rows))
	for _, space := range rows {
		spaces = append(spaces, space.ID)
	}
	for _, spaceID := range nodeaccess.RunSpaces(policies, nodeID, spaces) {
		if a.SpaceVisible(spaceID) {
			return true
		}
	}
	return false
}

// held is the grants and templates of the engine with the write laid over
// them.
func (v *View) held() (before, after authz.Held) {
	before = HeldBy(v.trees)
	templates, grants := map[uint64]*apigen.AuthzGrantTemplate{}, map[uint64]*apigen.AuthzGrant{}
	for h, c := range v.changes {
		switch h.Type {
		case grantTemplateT:
			templates[h.ID] = nil
			if c.After != nil {
				templates[h.ID] = c.After.Value.AuthzGrantTemplate
			}
		case grantT:
			grants[h.ID] = nil
			if c.After != nil {
				grants[h.ID] = c.After.Value.AuthzGrant
			}
		}
	}
	after = before.With(templates, grants)
	for h, c := range v.changes {
		if h.Type != userT {
			continue
		}
		delete(after.Approved, h.ID)
		if c.After != nil && approved(c.After.Value.User.Status) {
			after.Approved[h.ID] = struct{}{}
		}
	}
	return before, after
}

// accessEntity is the permissions of a grant or a grant template: the access
// kind, with no space.
func accessEntity(_ *View, a Access, c *Change) error {
	id := c.ID
	if c.Kind == pq.Create {
		id = 0
	}
	if c.Type == grantT && c.Kind != pq.Create && !a.Can(view, kAccess, 0, id) {
		return apigen.NoAccess(view, kAccess, authz.ErrNotFound)
	}
	if !a.Can(verbOf(c.Kind), kAccess, 0, id) {
		return apigen.NoAccess(verbOf(c.Kind), kAccess, ErrDenied)
	}
	if c.Kind != pq.Create && c.Before == nil {
		return apigen.NoAccess(view, kAccess, authz.ErrNotFound)
	}
	return nil
}

func grantType() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.AuthzGrant == nil {
				return 0, false
			}
			return e.Value.AuthzGrant.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetAuthzGrant(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			grant, err := pq.AuthzGrantEntity(row)
			if err != nil {
				return nil, err
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AuthzGrant: &grant}}, nil
		},
		Authorize: accessEntity,
		Context: func(v *View, c *Change) error {
			if c.After == nil {
				return nil
			}
			grant := c.After.Value.AuthzGrant
			_, after := v.held()
			if err := after.ValidateBindings(&grant.Grant); err != nil {
				return err
			}
			users := apigen.At{}.F(5)
			for tag, ids := range [][]uint64{grant.Users.ExactUsers.Value.Values, grant.Users.AllUsersExcluding.Value.Values} {
				for i, id := range ids {
					if !v.Exists(userT, id) {
						return apigen.NoAccess(view, kUser, authz.UserMissing(id), users.F(uint64(tag+1)).I(i))
					}
					if tag == 0 && !approved(v.Entity(userT, id).Value.User.Status) {
						return apigen.Breaks(apigen.LawAuthzUserSelectorExactUsersApproved, authz.UserNotApproved(id), users.F(1).I(i))
					}
				}
			}
			return nil
		},
	}
}

func grantTemplateType() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.AuthzGrantTemplate == nil {
				return 0, false
			}
			return e.Value.AuthzGrantTemplate.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetAuthzGrantTemplate(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			template, err := pq.AuthzGrantTemplateEntity(row)
			if err != nil {
				return nil, err
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AuthzGrantTemplate: &template}}, nil
		},
		Authorize: accessEntity,
		Context: func(v *View, c *Change) error {
			if c.After == nil {
				return nil
			}
			_, after := v.held()
			return after.ValidateTemplateUse(c.After.Value.AuthzGrantTemplate)
		},
	}
}

// adminRemains is the law that a write does not take the last grant that
// lets a user give grants. A cluster may hold none: the root key makes the
// first.
func adminRemains(v *View, _ []laws.Key) error {
	before, after := v.held()
	if !authz.LastAdmin(before, after) {
		return nil
	}
	c := v.first(grantT)
	if c == nil {
		c = v.first(grantTemplateT)
	}
	return c.refuse(apigen.Breaks(apigen.LawAccessAdminRemains, authz.ErrLastAdmin))
}

// ValidateGrantSources runs inside the write that offers grants on an invite
// or grants them during approval. An offer checks its targets once and
// does not keep them alive.
func ValidateGrantSources(ctx context.Context, q *pq.Queries, trees *Trees, sources []apigen.AuthzGrantSource) error {
	held := HeldBy(trees)
	for i := range sources {
		source := &sources[i]
		if err := held.ValidateSource(source); err != nil {
			return err
		}
		for _, ref := range source.References() {
			if ref.Type == grantTemplateT {
				continue // ValidateSource already checked the template and bindings.
			}
			if ref.Type == apigen.CoreEntityType_CORE_ENTITY_SPACE && ref.ID == 0 {
				return authz.Invalidf("a grant cannot name the system space")
			}
			md, err := q.MetadataOf(ctx, ref.Type, ref.ID)
			if err != nil {
				return err
			}
			if md == nil {
				return fmt.Errorf("%v %d: %w", ref.Type, ref.ID, authz.ErrNotFound)
			}
		}
	}
	return nil
}
