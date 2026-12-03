package acmeissue

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"slices"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeattempts"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var (
	ErrAttemptNotFound = errors.New("acme attempt not found")
	ErrAttemptClosed   = errors.New("acme attempt is closed")
	ErrNotInitiator    = errors.New("node is not the initiator of the acme attempt")
	ErrNotAnswering    = errors.New("node is not an answering node of the acme attempt")
	ErrWrongState      = errors.New("acme attempt is not in a state that takes this report")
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

// Deadline is how long an open attempt may go without a write before the
// primary fails it.
const Deadline = 5 * time.Minute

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

// stale lists the attempts of a hostname that written makes old: every one
// but the last issued attempt and the last attempt, once written is stored.
func stale(existing []*pq.AcmeIssuanceAttemptEvent, written apigen.AcmeIssuanceAttempt) []uint64 {
	all := make([]apigen.AcmeIssuanceAttempt, 0, len(existing)+1)
	for _, row := range existing {
		if row.AttemptID != written.ID {
			all = append(all, row.Value)
		}
	}
	all = append(all, written)
	var last, lastIssued uint64
	for _, a := range all {
		last = max(last, a.ID)
		if a.State == stateIssued {
			lastIssued = max(lastIssued, a.ID)
		}
	}
	var out []uint64
	for _, a := range all {
		if a.ID != last && a.ID != lastIssued {
			out = append(out, a.ID)
		}
	}
	slices.Sort(out)
	return out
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
		old := stale(existing, attempt)
		b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(pq.Create, id, attempt))
		deleteAttempts(ctx, b, old)
		return nil
	})
	return id, err
}

// PostChallenge records the challenge the initiator received from the CA. A
// repeat of the same challenge changes nothing.
func PostChallenge(ctx context.Context, store *state.Engine, nodeID, attemptID uint64, answer apigen.AcmeChallengeAnswer) error {
	return state.Write(store, apigen.NodeAuthor(nodeID), func(q *pq.Queries, b *state.Block) error {
		row, err := attemptByID(ctx, q, attemptID)
		if err != nil {
			return err
		}
		attempt := row.Value
		if attempt.Initiator != nodeID {
			return ErrNotInitiator
		}
		if answer.Token == "" || answer.KeyAuthorization == "" {
			return fmt.Errorf("%w: the challenge has no token or no key authorisation", ErrInvalidAttempt)
		}
		switch {
		case attempt.State == stateRequested:
		case attempt.State.ServesAnswer() && attempt.Challenge.Value.Token == answer.Token && attempt.Challenge.Value.KeyAuthorization == answer.KeyAuthorization:
			return nil
		case attempt.State.Open():
			return ErrWrongState
		default:
			return ErrAttemptClosed
		}
		attempt.State = stateChallengePosted
		attempt.Challenge = apigen.Some(answer)
		acmeattempts.Update(ctx, b, attempt)
		return nil
	})
}

// ReportReady records that an answering node serves the answer, and writes
// ChallengeReady in the same commit when the report completes the set. A
// repeated report, and a report for an attempt that is already ready, change
// nothing.
func ReportReady(ctx context.Context, store *state.Engine, now time.Time, nodeID, attemptID uint64) error {
	return state.Write(store, apigen.NodeAuthor(nodeID), func(q *pq.Queries, b *state.Block) error {
		row, err := attemptByID(ctx, q, attemptID)
		if err != nil {
			return err
		}
		attempt := row.Value
		if !slices.Contains(attempt.AnsweringNodes, nodeID) {
			return ErrNotAnswering
		}
		switch attempt.State {
		case stateChallengePosted:
		case stateChallengeReady:
			return nil
		case stateRequested:
			return ErrWrongState
		default:
			return ErrAttemptClosed
		}
		if acmeattempts.Reported(&attempt, nodeID) {
			return nil
		}
		attempt.ReadyReports = append(slices.Clone(attempt.ReadyReports), apigen.AcmeChallengeReadyReport{Node: nodeID, Time: time.UnixMilli(now.UnixMilli())})
		all, err := acmeattempts.Ready(ctx, q, &attempt)
		if err != nil {
			return err
		}
		if all {
			attempt.State = stateChallengeReady
		}
		acmeattempts.Update(ctx, b, attempt)
		return nil
	})
}

// ReportFailure closes an open attempt on its initiator's word.
func ReportFailure(ctx context.Context, store *state.Engine, now time.Time, nodeID, attemptID uint64, reason string) error {
	return state.Write(store, apigen.NodeAuthor(nodeID), func(q *pq.Queries, b *state.Block) error {
		row, err := attemptByID(ctx, q, attemptID)
		if err != nil {
			return err
		}
		if row.Value.Initiator != nodeID {
			return ErrNotInitiator
		}
		if !row.Value.State.Open() {
			return ErrAttemptClosed
		}
		acmeattempts.Update(ctx, b, acmeattempts.Failed(row.Value, reason, now.Add(acmeattempts.RetryDelay(row.Value.Attempt))))
		return nil
	})
}

// Fail closes an open attempt on the primary's decision. An attempt that is
// already closed is left as it is.
func Fail(ctx context.Context, store *state.Engine, attemptID uint64, reason string, retryAfter time.Time) error {
	return state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		row, err := attemptByID(ctx, q, attemptID)
		if err != nil {
			return err
		}
		if !row.Value.State.Open() {
			return nil
		}
		acmeattempts.Update(ctx, b, acmeattempts.Failed(row.Value, reason, retryAfter))
		return nil
	})
}

// Registration is an attempt whose initiator may register a certificate,
// read under the write lock, with the attempts the registration makes old.
type Registration struct {
	attempt apigen.AcmeIssuanceAttempt
	old     []uint64
}

func (r *Registration) Hostname() string { return r.attempt.Hostname }

// CheckRegistration is the validation of a certificate registration. It
// writes nothing.
func CheckRegistration(ctx context.Context, q *pq.Queries, nodeID, attemptID uint64) (*Registration, error) {
	row, err := attemptByID(ctx, q, attemptID)
	if err != nil {
		return nil, err
	}
	attempt := row.Value
	if attempt.Initiator != nodeID {
		return nil, ErrNotInitiator
	}
	switch attempt.State {
	case stateRequested, stateChallengeReady:
	case stateChallengePosted:
		return nil, ErrWrongState
	default:
		return nil, ErrAttemptClosed
	}
	existing, err := q.AcmeIssuanceAttemptsOfHostname(ctx, attempt.Hostname)
	if err != nil {
		return nil, err
	}
	issued := attempt
	issued.State = stateIssued
	return &Registration{attempt: attempt, old: stale(existing, issued)}, nil
}

// Apply writes the attempt as Issued with its certificate and deletes the
// attempts it makes old.
func (r *Registration) Apply(ctx context.Context, b *state.Block, certificate apigen.AcmeIssuedCertificate) {
	issued := r.attempt
	issued.State = stateIssued
	issued.Certificate = apigen.Some(certificate)
	acmeattempts.Update(ctx, b, issued)
	deleteAttempts(ctx, b, r.old)
}

// DeleteHostname deletes every attempt of a hostname inside an operation of
// the caller.
func DeleteHostname(ctx context.Context, q *pq.Queries, b *state.Block, hostname string) {
	rows := erru.Must(q.AcmeIssuanceAttemptsOfHostname(ctx, hostname))
	ids := make([]uint64, 0, len(rows))
	for _, row := range rows {
		ids = append(ids, row.AttemptID)
	}
	deleteAttempts(ctx, b, ids)
}
