package state

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	grantT         = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT
	grantTemplateT = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE
	userT          = apigen.CoreEntityType_CORE_ENTITY_USER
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

// ErrAuthor refuses an operation of an author that writes no operation
// group: a node other than the primary's, the root key, an invite and a
// recovery.
var ErrAuthor = fmt.Errorf("%w: this author writes no operation group", ErrDenied)

// HeldBy is the templates and grants of the state trees. The caller holds
// the state lock, and what it gets is the trees' own: it does not keep it
// past the lock.
func HeldBy(trees *Trees) authz.Held {
	return authz.Held{Templates: trees.Templates, Grants: trees.Grants}
}

// accessOf is the access of the author of an operation, read from the state
// before the operation. A user holds what its grants give, and less in an
// agent session where a grant says so. The node of the primary holds every
// permission: the primary writes as it of its own accord.
func (s *Engine) accessOf(v *View, author apigen.Author) (Access, error) {
	switch author.Kind {
	case apigen.AuthorKind_AUTHOR_KIND_NODE:
		if author.ID == s.self {
			return everyPermission{}, nil
		}
	case apigen.AuthorKind_AUTHOR_KIND_USER:
		if s.rules == nil || s.rulesGen != v.trees.AccessGen {
			s.rules, s.rulesGen = HeldBy(v.trees).With(nil, nil).Rules(), v.trees.AccessGen
		}
		delegated := author.Session.Present && author.Session.Value.Value.AgentSession != nil
		return &userAccess{v: v, rules: s.rules, user: author.ID, delegated: delegated}, nil
	}
	return nil, refused(ErrAuthor)
}

type everyPermission struct{}

func (everyPermission) Can(apigen.AuthzVerb, apigen.AuthzEntityKind, uint64, uint64) bool {
	return true
}
func (everyPermission) SpaceVisible(uint64) bool { return true }
func (everyPermission) NodeVisible(uint64) bool  { return true }

type userAccess struct {
	v         *View
	rules     *authz.Rules
	user      uint64
	delegated bool
}

func (a *userAccess) Can(verb apigen.AuthzVerb, kind apigen.AuthzEntityKind, spaceID, entityID uint64) bool {
	req := authz.RequestedAccess{Verb: verb, SpaceID: spaceID, EntityType: kind, EntityID: entityID, Delegated: a.delegated}
	return authz.SystemSpaceAllows(req) && a.rules.HasAccess(a.user, req)
}

func (a *userAccess) SpaceVisible(spaceID uint64) bool {
	return a.rules.SpaceVisible(a.user, spaceID, a.delegated)
}

func (a *userAccess) NodeVisible(nodeID uint64) bool {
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
		if spaceID != internaldeploy.SpaceID && a.SpaceVisible(spaceID) {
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
	return before, before.With(templates, grants)
}

// accessEntity is the permissions of a grant or a grant template: the access
// kind, with no space.
func accessEntity(_ *View, a Access, c *Change) error {
	id := c.ID
	if c.Kind == pq.Create {
		id = 0
	}
	if !a.Can(verbOf(c.Kind), kAccess, 0, id) {
		return ErrDenied
	}
	if c.Kind != pq.Create && c.Before == nil {
		return authz.ErrNotFound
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
			if err := after.ValidateSource(&grant.Grant); err != nil {
				return err
			}
			for _, id := range authz.NamedUsers(grant.Users) {
				if !v.Exists(userT, id) {
					return authz.UserMissing(id)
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
	return c.refuse(authz.ErrLastAdmin)
}
