// Package acmeattempts holds the rules of an ACME issuance attempt that the
// issuance manager applies: the failure of an attempt, and whether a node is
// connected. The disconnect of a node settles its attempts in the engine
// (state.NodeDisconnected).
package acmeattempts

import (
	"context"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	stateFailed = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
)

func Connected(ctx context.Context, q *pq.Queries, nodeID uint64) (bool, error) {
	status, err := q.LatestNodeObservedStatus(ctx, nodeID)
	if err != nil {
		return false, err
	}
	return status.IsConnected, nil
}

func Failed(attempt apigen.AcmeIssuanceAttempt, reason string, retryAfter time.Time) apigen.AcmeIssuanceAttempt {
	attempt.State = stateFailed
	attempt.Failure = apigen.Some(apigen.AcmeIssuanceFailure{Reason: reason, RetryAfter: time.UnixMilli(retryAfter.UnixMilli())})
	return attempt
}
