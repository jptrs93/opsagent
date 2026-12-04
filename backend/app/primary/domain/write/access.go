package write

import (
	"context"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	grantT         = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT
	grantTemplateT = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE
	userT          = apigen.CoreEntityType_CORE_ENTITY_USER
)

// held is the grants and templates of the engine with the write laid over
// them. It is read inside the lock.
func (v *View) held() (before, after authz.Held) {
	before = authz.HeldBy(v.trees)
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
	of := func(e *apigen.CoreEntity) *apigen.AuthzGrant {
		if e == nil {
			return nil
		}
		return e.Value.AuthzGrant
	}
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
				return found(nil, err)
			}
			grant, err := pq.AuthzGrantEntity(row)
			if err != nil {
				return nil, err
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AuthzGrant: &grant}}, nil
		},
		Shape:     func(after *apigen.CoreEntity) error { return authz.ValidateGrant(after.Value.AuthzGrant) },
		Change:    func(_ *View, c *Change) error { return authz.ValidateGrantChange(of(c.Before), of(c.After)) },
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
	of := func(e *apigen.CoreEntity) *apigen.AuthzGrantTemplate {
		if e == nil {
			return nil
		}
		return e.Value.AuthzGrantTemplate
	}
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
				return found(nil, err)
			}
			template, err := pq.AuthzGrantTemplateEntity(row)
			if err != nil {
				return nil, err
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AuthzGrantTemplate: &template}}, nil
		},
		Shape:     func(after *apigen.CoreEntity) error { return authz.ValidateTemplate(after.Value.AuthzGrantTemplate) },
		Change:    func(_ *View, c *Change) error { return authz.ValidateTemplateChange(of(c.Before), of(c.After)) },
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
