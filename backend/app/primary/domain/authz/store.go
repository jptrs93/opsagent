package authz

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func meta(seq, now, author int64, verb apigen.AuthzVerb) pq.EventMeta {
	return pq.EventMeta{GlobalSeq: seq, EventTime: now, Author: author, EventType: verb}
}

func templateEntity(id uint64, name string, builtin bool, blob []byte) (apigen.AuthzGrantTemplate, error) {
	return pq.AuthzGrantTemplateEntity(pq.AuthzGrantTemplateRow{ID: id, Name: name, Builtin: builtin, DataBlob: blob})
}

func insertGrantTemplate(store *state.Service, row GrantTemplateRow) (uint64, error) {
	ctx := context.Background()
	var id uint64
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
		if err != nil {
			return err
		}
		entity, err := templateEntity(id, row.Name, false, row.Blob)
		if err != nil {
			return err
		}
		return q.Apply(ctx, u, pq.AuthzGrantTemplateMutation(meta(u.Seq, row.CreatedAt, row.Author, apigen.AuthzVerb_AUTHZ_VERB_CREATE), entity))
	})
	return id, err
}

func updateGrantTemplate(store *state.Service, id uint64, name string, blob []byte, author, updatedAt int64) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		prev, err := q.GetAuthzGrantTemplate(ctx, id)
		if err != nil {
			return err
		}
		entity, err := templateEntity(id, name, prev.Builtin, blob)
		if err != nil {
			return err
		}
		return q.Apply(ctx, u, pq.AuthzGrantTemplateMutation(meta(u.Seq, updatedAt, author, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), entity))
	})
}

func deleteGrantTemplate(store *state.Service, id uint64, author int64) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		if _, err := q.GetAuthzGrantTemplate(ctx, id); err != nil {
			return err
		}
		return q.Apply(ctx, u, pq.DeleteMutation(meta(u.Seq, time.Now().UnixMilli(), author, 0), apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, id))
	})
}

// upsertBuiltinGrantTemplate writes a builtin template when it is missing or
// differs from the shipped definition, and nothing otherwise.
func upsertBuiltinGrantTemplate(store *state.Service, id uint64, name string, blob []byte) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		prev, err := q.GetAuthzGrantTemplate(ctx, id)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return err
		}
		now := time.Now().UnixMilli()
		verb := apigen.AuthzVerb_AUTHZ_VERB_CREATE
		switch {
		case errors.Is(err, sql.ErrNoRows):
		case prev.Name != name || !prev.Builtin || !bytes.Equal(prev.DataBlob, blob):
			verb = apigen.AuthzVerb_AUTHZ_VERB_UPDATE
		default:
			return nil
		}
		entity, err := templateEntity(id, name, true, blob)
		if err != nil {
			return err
		}
		return q.Apply(ctx, u, pq.AuthzGrantTemplateMutation(meta(u.Seq, now, 0, verb), entity))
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

func insertGrant(store *state.Service, rec *apigen.AuthzGrant, author, now int64) (uint64, error) {
	ctx := context.Background()
	var id uint64
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		if err := requireUsers(ctx, q, rec.Users); err != nil {
			return err
		}
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		if err != nil {
			return err
		}
		return q.Apply(ctx, u, pq.AuthzGrantMutation(meta(u.Seq, now, author, apigen.AuthzVerb_AUTHZ_VERB_CREATE), id, *rec))
	})
	return id, err
}

func updateGrant(store *state.Service, id uint64, expectedSeq int64, rec *apigen.AuthzGrant, author, now int64) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		prev, err := q.GetAuthzGrant(ctx, id)
		if err != nil {
			return err
		}
		if expectedSeq != 0 && prev.Seq > expectedSeq {
			return ErrVersionConflict
		}
		if err := requireUsers(ctx, q, rec.Users); err != nil {
			return err
		}
		return q.Apply(ctx, u, pq.AuthzGrantMutation(meta(u.Seq, now, author, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), id, *rec))
	})
}

func deleteGrant(store *state.Service, id uint64, author int64) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		if _, err := q.GetAuthzGrant(ctx, id); err != nil {
			return err
		}
		return q.Apply(ctx, u, pq.DeleteMutation(meta(u.Seq, time.Now().UnixMilli(), author, 0), apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, id))
	})
}

func ensureBuiltinGrants(store *state.Service) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		now := time.Now().UnixMilli()
		var ms []pq.Mutation
		for _, want := range builtinGrants() {
			prev := held[want.Builtin]
			if prev == nil {
				id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
				if err != nil {
					return err
				}
				ms = append(ms, pq.AuthzGrantMutation(meta(u.Seq, now, 0, apigen.AuthzVerb_AUTHZ_VERB_CREATE), id, want))
				continue
			}
			if sameGrantDefinition(prev, &want) {
				continue
			}
			want.Disabled = prev.Disabled
			ms = append(ms, pq.AuthzGrantMutation(meta(u.Seq, now, 0, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), prev.ID, want))
		}
		if len(ms) == 0 {
			return nil
		}
		return q.Apply(ctx, u, ms...)
	})
}
