package grants

import (
	"context"
	"database/sql"
	"errors"
	"slices"

	"github.com/jptrs93/opsagent/backend/lib/authz"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// The writes below apply a grant or a template with none of its rules, for
// the tests of what the store holds.

type GrantTemplateRow struct {
	Name string
	Blob []byte
}

func templateEntity(id uint64, name string, builtin bool, blob []byte) (apigen.AuthzGrantTemplate, error) {
	return pq.AuthzGrantTemplateEntity(pq.AuthzGrantTemplateRow{ID: id, Name: name, Builtin: builtin, DataBlob: blob})
}

func insertGrantTemplate(store *state.Engine, author apigen.Author, row GrantTemplateRow) (uint64, error) {
	ctx := context.Background()
	var id uint64
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		var err error
		id, err = q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
		if err != nil {
			return err
		}
		entity, err := templateEntity(id, row.Name, false, row.Blob)
		if err != nil {
			return err
		}
		b.Apply(ctx, pq.AuthzGrantTemplateMutation(pq.Create, entity))
		return nil
	})
	return id, err
}

func updateGrantTemplate(store *state.Engine, author apigen.Author, id uint64, name string, blob []byte) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		prev, err := q.GetAuthzGrantTemplate(ctx, id)
		if err != nil {
			return err
		}
		entity, err := templateEntity(id, name, prev.Builtin, blob)
		if err != nil {
			return err
		}
		b.Apply(ctx, pq.AuthzGrantTemplateMutation(pq.Update, entity))
		return nil
	})
}

func deleteGrantTemplate(store *state.Engine, author apigen.Author, id uint64) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		if _, err := q.GetAuthzGrantTemplate(ctx, id); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, id))
		return nil
	})
}

func insertGrant(store *state.Engine, author apigen.Author, rec *apigen.AuthzGrant) (uint64, error) {
	ctx := context.Background()
	var id uint64
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		if err := requireUsers(ctx, q, rec.Users); err != nil {
			return err
		}
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		if err != nil {
			return err
		}
		b.Apply(ctx, pq.AuthzGrantMutation(pq.Create, id, *rec))
		return nil
	})
	return id, err
}

func updateGrant(store *state.Engine, author apigen.Author, id uint64, expectedBlockSeq int64, rec *apigen.AuthzGrant) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		prev, err := q.GetAuthzGrant(ctx, id)
		if err != nil {
			return err
		}
		if expectedBlockSeq != 0 && prev.Meta.BlockSeq() > expectedBlockSeq {
			return authz.ErrVersionConflict
		}
		if err := requireUsers(ctx, q, rec.Users); err != nil {
			return err
		}
		b.Apply(ctx, pq.AuthzGrantMutation(pq.Update, id, *rec))
		return nil
	})
}

func deleteGrant(store *state.Engine, author apigen.Author, id uint64) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		if _, err := q.GetAuthzGrant(ctx, id); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, id))
		return nil
	})
}

// The writes below run the rules of a grant and of a template and take no
// permission, for the tests of this package. A user writes a grant or a
// template through the write of whole-entity mutations, which runs the same
// rules.

func (s *Service) CreateGrantTemplate(name string, spec *apigen.AuthzGrantTemplateSpec, author apigen.Author) (*apigen.AuthzGrantTemplate, error) {
	if err := authz.ValidateTemplateSpec(name, spec); err != nil {
		return nil, err
	}
	rec := &apigen.AuthzGrantTemplate{Name: name, Spec: authz.CloneTemplateSpec(spec)}
	ctx := context.Background()
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		if state.HeldBy(b.Trees()).TemplateNameTaken(name, 0) {
			return authz.ErrNameTaken
		}
		id, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
		if err != nil {
			return err
		}
		rec.ID = id
		b.Apply(ctx, pq.AuthzGrantTemplateMutation(pq.Create, *rec))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return authz.CloneTemplate(rec), nil
}

func (s *Service) UpdateGrantTemplate(id uint64, name string, spec *apigen.AuthzGrantTemplateSpec, author apigen.Author) (*apigen.AuthzGrantTemplate, error) {
	if err := authz.ValidateTemplateSpec(name, spec); err != nil {
		return nil, err
	}
	rec := &apigen.AuthzGrantTemplate{ID: id, Name: name, Spec: authz.CloneTemplateSpec(spec)}
	ctx := context.Background()
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		held := state.HeldBy(b.Trees())
		existing := held.Templates[id]
		if existing == nil {
			return authz.ErrNotFound
		}
		if err := authz.ValidateTemplateChange(existing, rec); err != nil {
			return err
		}
		if held.TemplateNameTaken(name, id) {
			return authz.ErrNameTaken
		}
		if err := held.ValidateTemplateUse(rec); err != nil {
			return err
		}
		b.Apply(ctx, pq.AuthzGrantTemplateMutation(pq.Update, *rec))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return authz.CloneTemplate(rec), nil
}

func (s *Service) DeleteGrantTemplate(id uint64, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		held := state.HeldBy(b.Trees())
		existing := held.Templates[id]
		if existing == nil {
			return authz.ErrNotFound
		}
		if err := authz.ValidateTemplateChange(existing, nil); err != nil {
			return err
		}
		if held.TemplateInUse(id) {
			return authz.ErrTemplateInUse
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, id))
		return nil
	})
}

// validateGrantWrite is the rules of a grant that read the held state: its
// source, its name and the users it names.
func validateGrantWrite(ctx context.Context, q *pq.Queries, held authz.Held, rec *apigen.AuthzGrant) error {
	if err := held.ValidateSource(&rec.Grant); err != nil {
		return err
	}
	if err := authz.ValidateGrant(rec); err != nil {
		return err
	}
	if held.GrantNameTaken(rec) {
		return authz.ErrGrantNameTaken
	}
	return requireUsers(ctx, q, rec.Users)
}

func (s *Service) CreateGrant(g *apigen.AuthzGrant, author apigen.Author) (*apigen.AuthzGrant, error) {
	if g == nil {
		return nil, authz.Invalidf("authz: grant is empty")
	}
	// A copy encodes the grant, and a grant its schema refuses does not
	// encode. The source is checked first so that the refusal is its own.
	if err := s.current().held.ValidateSource(&g.Grant); err != nil {
		return nil, err
	}
	rec := authz.CloneGrant(g)
	rec.ID = 0
	rec.Builtin = apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE
	ctx := context.Background()
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		if err := validateGrantWrite(ctx, q, state.HeldBy(b.Trees()), rec); err != nil {
			return err
		}
		id, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		if err != nil {
			return err
		}
		rec.ID = id
		b.Apply(ctx, pq.AuthzGrantMutation(pq.Create, id, *rec))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return authz.CloneGrant(rec), nil
}

// UpdateGrant replaces the grant. expectedBlockSeq 0 skips the version check. A
// builtin grant accepts no change.
func (s *Service) UpdateGrant(id uint64, expectedBlockSeq int64, g *apigen.AuthzGrant, author apigen.Author) (*apigen.AuthzGrant, error) {
	if g == nil {
		return nil, authz.Invalidf("authz: grant is empty")
	}
	// A copy encodes the grant, and a grant its schema refuses does not
	// encode. The source is checked first so that the refusal is its own.
	if err := s.current().held.ValidateSource(&g.Grant); err != nil {
		return nil, err
	}
	rec := authz.CloneGrant(g)
	rec.ID = id
	ctx := context.Background()
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		held := state.HeldBy(b.Trees())
		prev := held.Grants[id]
		if prev == nil {
			return authz.ErrNotFound
		}
		rec.Builtin = prev.Builtin
		if err := authz.ValidateGrantChange(prev, rec); err != nil {
			return err
		}
		if err := validateGrantWrite(ctx, q, held, rec); err != nil {
			return err
		}
		if authz.LastAdmin(held, held.With(nil, map[uint64]*apigen.AuthzGrant{id: rec})) {
			return authz.ErrLastAdmin
		}
		md, err := q.MetadataOf(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, id)
		if err != nil {
			return err
		}
		if expectedBlockSeq != 0 && md.BlockSeq() > expectedBlockSeq {
			return authz.ErrVersionConflict
		}
		b.Apply(ctx, pq.AuthzGrantMutation(pq.Update, id, *rec))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return authz.CloneGrant(rec), nil
}

func (s *Service) DeleteGrant(id uint64, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		held := state.HeldBy(b.Trees())
		prev := held.Grants[id]
		if prev == nil {
			return authz.ErrNotFound
		}
		if err := authz.ValidateGrantChange(prev, nil); err != nil {
			return err
		}
		if authz.LastAdmin(held, held.With(nil, map[uint64]*apigen.AuthzGrant{id: nil})) {
			return authz.ErrLastAdmin
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, id))
		return nil
	})
}

func requireUsers(ctx context.Context, q *pq.Queries, sel apigen.AuthzUserSelector) error {
	for _, id := range append(slices.Clone(sel.ExactUsers.Value.Values), sel.AllUsersExcluding.Value.Values...) {
		if _, err := q.GetUserRow(ctx, id); err != nil {
			if errors.Is(err, sql.ErrNoRows) {
				return authz.Invalidf("authz: user %d does not exist", id)
			}
			return err
		}
	}
	return nil
}
