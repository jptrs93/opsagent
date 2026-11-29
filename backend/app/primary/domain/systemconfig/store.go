package systemconfig

import (
	"context"
	"database/sql"
	"errors"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func LatestRevision(q *pq.Queries) (pq.SystemConfigRevision, error) {
	return q.GetSystemConfig(context.Background())
}

// AppendRevision writes the settings document and returns the seq of the
// write, which is the revision's version.
func AppendRevision(store *state.Service, author int64, blob []byte, inlockValidate func(*pq.Queries) error) (int64, error) {
	ctx := context.Background()
	var id int64
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		if inlockValidate != nil {
			if err := inlockValidate(q); err != nil {
				return err
			}
		}
		eventType := apigen.AuthzVerb_AUTHZ_VERB_UPDATE
		if _, err := q.GetSystemConfig(ctx); errors.Is(err, sql.ErrNoRows) {
			eventType = apigen.AuthzVerb_AUTHZ_VERB_CREATE
		} else if err != nil {
			return err
		}
		cfg, err := apigen.DecodeSystemConfig(blob)
		if err != nil {
			return err
		}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: author, EventType: eventType}
		id = u.Seq
		return q.Apply(ctx, u, pq.SystemConfigMutation(meta, cfg))
	})
	return id, err
}
