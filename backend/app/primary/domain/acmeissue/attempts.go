package acmeissue

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeattempts"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var (
	ErrAttemptNotFound = errors.New("acme attempt not found")
	ErrOpenAttempt     = errors.New("hostname has an open acme attempt")
	ErrInvalidAttempt  = errors.New("invalid acme attempt")
)

const (
	stateRequested       = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED
	stateChallengePosted = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED
	stateChallengeReady  = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY
	stateIssued          = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED
	stateFailed          = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
)

type NewAttempt struct {
	Hostname       string
	Attempt        uint32
	Method         apigen.AcmeChallenge
	Initiator      uint64
	AnsweringNodes []uint64
}

func attemptByID(ctx context.Context, q *pq.Queries, id uint64) (*pq.AcmeIssuanceAttemptEvent, error) {
	row, err := q.GetAcmeIssuanceAttempt(ctx, id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, ErrAttemptNotFound
	}
	return row, err
}

func deleteAttempts(ctx context.Context, b *state.Block, ids []uint64) {
	for _, id := range ids {
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, id))
	}
}

// Create writes a Requested attempt and deletes the attempts it makes old.
// The primary decides that a certificate is needed, so it is the author.
func Create(ctx context.Context, store *state.Engine, n NewAttempt) (uint64, error) {
	var id uint64
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		attempt := apigen.AcmeIssuanceAttempt{
			Hostname:       n.Hostname,
			Attempt:        n.Attempt,
			Method:         n.Method,
			Initiator:      n.Initiator,
			AnsweringNodes: slices.Clone(n.AnsweringNodes),
			State:          stateRequested,
		}
		slices.Sort(attempt.AnsweringNodes)
		attempt.AnsweringNodes = slices.Compact(attempt.AnsweringNodes)
		if err := attempt.Validate(); err != nil {
			return fmt.Errorf("%w: %v", ErrInvalidAttempt, err)
		}
		if !slices.Contains(attempt.AnsweringNodes, attempt.Initiator) {
			return fmt.Errorf("%w: the initiator is not an answering node", ErrInvalidAttempt)
		}
		existing, err := q.AcmeIssuanceAttemptsOfHostname(ctx, n.Hostname)
		if err != nil {
			return err
		}
		for _, row := range existing {
			if row.Value.State.Open() {
				return ErrOpenAttempt
			}
		}
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT)
		if err != nil {
			return err
		}
		attempt.ID = id
		old := state.SupersededAcmeAttempts(existing, attempt)
		b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(pq.Create, id, attempt))
		deleteAttempts(ctx, b, old)
		return nil
	})
	return id, err
}

// Fail closes an open attempt on the primary's decision. It is a write of
// the operation group of its own: the attempt as the caller read it, with
// the state failed and its failure, as the version after the one that was
// read. A refusal is a *state.OperationError. An attempt that was written
// since the caller read it refuses the write as stale (state.ErrVersion),
// and the caller reads the attempt again before it decides.
func Fail(ctx context.Context, store *state.Engine, read *pq.AcmeIssuanceAttemptEvent, reason string, retryAfter time.Time) error {
	failure := pq.AcmeIssuanceAttemptMutation(pq.Update, read.AttemptID, acmeattempts.Failed(read.Value, reason, retryAfter))
	failure.Version = read.Meta.Authorship.Version + 1
	_, err := store.Submit(ctx, state.Operation{
		Author:    store.Self(),
		Group:     apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_FAILURE,
		Mutations: []apigen.Mutation{failure.Wire()},
	}).Wait(ctx)
	return err
}
