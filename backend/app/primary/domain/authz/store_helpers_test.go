package authz

import (
	"context"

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
