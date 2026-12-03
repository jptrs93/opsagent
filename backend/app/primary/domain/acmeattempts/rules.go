// Package acmeattempts holds the rules of an ACME issuance attempt that the
// packages below the issuance manager apply, which the mutation that writes a
// node's disconnect is one of.
package acmeattempts

import (
	"context"
	"database/sql"
	"errors"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const (
	stateChallengePosted = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED
	stateChallengeReady  = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY
	stateFailed          = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
)

var retryDelays = []time.Duration{time.Minute, 5 * time.Minute, 30 * time.Minute, 2 * time.Hour, 6 * time.Hour, 24 * time.Hour}

// RetryDelay is the wait after the failure of the attempt numbered attempt.
func RetryDelay(attempt uint32) time.Duration {
	if attempt < 1 {
		attempt = 1
	}
	if int(attempt) > len(retryDelays) {
		return retryDelays[len(retryDelays)-1]
	}
	return retryDelays[attempt-1]
}

func Update(ctx context.Context, b *state.Block, attempt apigen.AcmeIssuanceAttempt) {
	b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(pq.Update, attempt.ID, attempt))
}

func Connected(ctx context.Context, q *pq.Queries, nodeID uint64) (bool, error) {
	status, err := q.GetLatestNodeStatus(ctx, nodeID)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return status.IsConnected, nil
}

func Reported(attempt *apigen.AcmeIssuanceAttempt, nodeID uint64) bool {
	return slices.ContainsFunc(attempt.ReadyReports, func(r apigen.AcmeChallengeReadyReport) bool { return r.Node == nodeID })
}

// Ready reports whether every connected answering node of the attempt has a
// ready report.
func Ready(ctx context.Context, q *pq.Queries, attempt *apigen.AcmeIssuanceAttempt) (bool, error) {
	for _, node := range attempt.AnsweringNodes {
		if Reported(attempt, node) {
			continue
		}
		is, err := Connected(ctx, q, node)
		if err != nil {
			return false, err
		}
		if is {
			return false, nil
		}
	}
	return true, nil
}

func Failed(attempt apigen.AcmeIssuanceAttempt, reason string, retryAfter time.Time) apigen.AcmeIssuanceAttempt {
	attempt.State = stateFailed
	attempt.Failure = apigen.Some(apigen.AcmeIssuanceFailure{Reason: reason, RetryAfter: time.UnixMilli(retryAfter.UnixMilli())})
	return attempt
}

func must[T any](v T, err error) T {
	if err != nil {
		panic(err)
	}
	return v
}

// NodeDisconnected is the evaluation of the open attempts that name a node
// that is no longer connected: an attempt whose initiator it is fails, and an
// attempt that waited for its ready report alone becomes ready. The mutation
// that writes the disconnect, or the eviction, calls it after that write. It
// returns no error: nothing in it rejects a write, and a storage failure has
// stopped the process.
func NodeDisconnected(ctx context.Context, q *pq.Queries, b *state.Block, now time.Time, nodeID uint64) {
	var writes []apigen.AcmeIssuanceAttempt
	for _, row := range must(q.OpenAcmeIssuanceAttempts(ctx)) {
		attempt := row.Value
		switch {
		case attempt.Initiator == nodeID:
			writes = append(writes, Failed(attempt, "the initiator disconnected", now.Add(RetryDelay(attempt.Attempt))))
		case attempt.State == stateChallengePosted && slices.Contains(attempt.AnsweringNodes, nodeID):
			if must(Ready(ctx, q, &attempt)) {
				attempt.State = stateChallengeReady
				writes = append(writes, attempt)
			}
		}
	}
	for _, attempt := range writes {
		Update(ctx, b, attempt)
	}
}
