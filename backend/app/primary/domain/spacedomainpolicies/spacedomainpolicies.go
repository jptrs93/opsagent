// Package spacedomainpolicies stores the cluster's space domain policies and
// keeps them consistent with the ingress routes deployments already hold: a
// policy write that would leave a route unpermitted is refused, for the
// current version of a deployment and for a version an instance still runs.
package spacedomainpolicies

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func ByID(q *pq.Queries, id uint64) *pq.SpaceDomainPolicyEvent {
	row, err := q.GetSpaceDomainPolicy(context.Background(), id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	if err != nil {
		panic(err)
	}
	return row
}

// Values lists the live policies in id order.
func Values(ctx context.Context, q *pq.Queries) ([]apigen.SpaceDomainPolicy, error) {
	rows, err := q.ListSpaceDomainPolicies(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]apigen.SpaceDomainPolicy, 0, len(rows))
	for _, row := range rows {
		out = append(out, row.Value)
	}
	return out, nil
}
