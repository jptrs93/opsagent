package instances

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func Live(ctx context.Context, q *pq.Queries, instanceID uint64) (*apigen.Instance, error) {
	event, err := q.GetInstance(ctx, instanceID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if event.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		return nil, nil
	}
	inst := event.Value
	return &inst, nil
}
