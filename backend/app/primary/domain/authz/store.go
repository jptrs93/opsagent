package authz

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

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

// upsertBuiltinGrantTemplate writes a builtin template when it is missing or
// differs from the shipped definition, and nothing otherwise.
func upsertBuiltinGrantTemplate(store *state.Engine, id uint64, name string, blob []byte) error {
	ctx := context.Background()
	return state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		prev, err := q.GetAuthzGrantTemplate(ctx, id)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return err
		}
		kind := pq.Create
		switch {
		case errors.Is(err, sql.ErrNoRows):
		case prev.Name != name || !prev.Builtin || !bytes.Equal(prev.DataBlob, blob):
			kind = pq.Update
		default:
			return nil
		}
		entity, err := templateEntity(id, name, true, blob)
		if err != nil {
			return err
		}
		b.Apply(ctx, pq.AuthzGrantTemplateMutation(kind, entity))
		return nil
	})
}

func requireUsers(ctx context.Context, q *pq.Queries, sel apigen.AuthzUserSelector) error {
	for _, id := range append(slices.Clone(sel.ExactUsers.Value.Values), sel.AllUsersExcluding.Value.Values...) {
		if _, err := q.GetUser(ctx, id); err != nil {
			if errors.Is(err, sql.ErrNoRows) {
				return invalidf("authz: user %d does not exist", id)
			}
			return err
		}
	}
	return nil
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
			return ErrVersionConflict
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

func ensureBuiltinGrants(store *state.Engine) error {
	ctx := context.Background()
	return state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		rows, err := q.ListAuthzGrants(ctx)
		if err != nil {
			return err
		}
		held := map[apigen.AuthzGrantBuiltin]*apigen.AuthzGrant{}
		for _, row := range rows {
			if row.Builtin == apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE {
				continue
			}
			rec, err := pq.AuthzGrantEntity(row)
			if err != nil {
				return err
			}
			held[row.Builtin] = &rec
		}
		var ms []pq.Mutation
		for _, want := range builtinGrants() {
			prev := held[want.Builtin]
			if prev == nil {
				id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
				if err != nil {
					return err
				}
				ms = append(ms, pq.AuthzGrantMutation(pq.Create, id, want))
				continue
			}
			if sameGrantDefinition(prev, &want) {
				continue
			}
			ms = append(ms, pq.AuthzGrantMutation(pq.Update, prev.ID, want))
		}
		if len(ms) == 0 {
			return nil
		}
		b.Apply(ctx, ms...)
		return nil
	})
}
