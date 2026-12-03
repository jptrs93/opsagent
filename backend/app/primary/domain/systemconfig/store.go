package systemconfig

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func LatestRevision(q *pq.Queries) (pq.SystemConfigRevision, error) {
	return q.GetSystemConfig(context.Background())
}

// AppendRevision writes the settings document and returns the number of the
// block of the write, which is the revision's version.
func AppendRevision(store *state.Engine, author apigen.Author, blob []byte, inlockValidate func(*pq.Queries) error) (int64, error) {
	ctx := context.Background()
	var id int64
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		if inlockValidate != nil {
			if err := inlockValidate(q); err != nil {
				return err
			}
		}
		kind := pq.Update
		if _, err := q.GetSystemConfig(ctx); errors.Is(err, sql.ErrNoRows) {
			kind = pq.Create
		} else if err != nil {
			return err
		}
		cfg, err := apigen.DecodeSystemConfig(blob)
		if err != nil {
			return err
		}
		id = b.Seq()
		b.Apply(ctx, pq.SystemConfigMutation(kind, cfg))
		return nil
	})
	return id, err
}
