package acmeissue

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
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

type NewAttempt struct {
	Hostname       string
	Attempt        uint32
	Method         apigen.AcmeChallenge
	Initiator      uint64
	AnsweringNodes []uint64
}

func meta(u *state.WriteUpdate, now time.Time, verb apigen.AuthzVerb) pq.EventMeta {
	return pq.EventMeta{GlobalSeq: u.Seq, EventTime: now.UnixMilli(), EventType: verb}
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

func deleteAttempts(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, now time.Time, ids []uint64) error {
	for _, id := range ids {
		if err := q.Apply(ctx, u, pq.DeleteMutation(meta(u, now, 0), apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, id)); err != nil {
			return err
		}
	}
	return nil
}

// Create writes a Requested attempt and deletes the attempts it makes old.
func Create(ctx context.Context, store *state.Service, now time.Time, n NewAttempt) (uint64, error) {
	var id uint64
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		if err := q.Apply(ctx, u, pq.AcmeIssuanceAttemptMutation(meta(u, now, apigen.AuthzVerb_AUTHZ_VERB_CREATE), id, attempt)); err != nil {
			return err
		}
		return deleteAttempts(ctx, q, u, now, old)
	})
	return id, err
}

func update(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, now time.Time, attempt apigen.AcmeIssuanceAttempt) error {
	return q.Apply(ctx, u, pq.AcmeIssuanceAttemptMutation(meta(u, now, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), attempt.ID, attempt))
}

// PostChallenge records the challenge the initiator received from the CA. A
// repeat of the same challenge changes nothing.
func PostChallenge(ctx context.Context, store *state.Service, now time.Time, nodeID, attemptID uint64, answer apigen.AcmeChallengeAnswer) error {
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return update(ctx, q, u, now, attempt)
	})
}

func connected(ctx context.Context, q *pq.Queries, nodeID uint64) (bool, error) {
	status, err := q.GetLatestNodeStatus(ctx, nodeID)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return status.IsConnected, nil
}

func reported(attempt *apigen.AcmeIssuanceAttempt, nodeID uint64) bool {
	return slices.ContainsFunc(attempt.ReadyReports, func(r apigen.AcmeChallengeReadyReport) bool { return r.Node == nodeID })
}

// ready reports whether every connected answering node of the attempt has a
// ready report.
func ready(ctx context.Context, q *pq.Queries, attempt *apigen.AcmeIssuanceAttempt) (bool, error) {
	for _, node := range attempt.AnsweringNodes {
		if reported(attempt, node) {
			continue
		}
		is, err := connected(ctx, q, node)
		if err != nil {
			return false, err
		}
		if is {
			return false, nil
		}
	}
	return true, nil
}

// ReportReady records that an answering node serves the answer, and writes
// ChallengeReady in the same commit when the report completes the set. A
// repeated report, and a report for an attempt that is already ready, change
// nothing.
func ReportReady(ctx context.Context, store *state.Service, now time.Time, nodeID, attemptID uint64) error {
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		if reported(&attempt, nodeID) {
			return nil
		}
		attempt.ReadyReports = append(slices.Clone(attempt.ReadyReports), apigen.AcmeChallengeReadyReport{Node: nodeID, Time: time.UnixMilli(now.UnixMilli())})
		all, err := ready(ctx, q, &attempt)
		if err != nil {
			return err
		}
		if all {
			attempt.State = stateChallengeReady
		}
		return update(ctx, q, u, now, attempt)
	})
}

func failed(attempt apigen.AcmeIssuanceAttempt, reason string, retryAfter time.Time) apigen.AcmeIssuanceAttempt {
	attempt.State = stateFailed
	attempt.Failure = apigen.Some(apigen.AcmeIssuanceFailure{Reason: reason, RetryAfter: time.UnixMilli(retryAfter.UnixMilli())})
	return attempt
}

// ReportFailure closes an open attempt on its initiator's word.
func ReportFailure(ctx context.Context, store *state.Service, now time.Time, nodeID, attemptID uint64, reason string) error {
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return update(ctx, q, u, now, failed(row.Value, reason, now.Add(RetryDelay(row.Value.Attempt))))
	})
}

// Fail closes an open attempt on the primary's decision. An attempt that is
// already closed is left as it is.
func Fail(ctx context.Context, store *state.Service, now time.Time, attemptID uint64, reason string, retryAfter time.Time) error {
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		row, err := attemptByID(ctx, q, attemptID)
		if err != nil {
			return err
		}
		if !row.Value.State.Open() {
			return nil
		}
		return update(ctx, q, u, now, failed(row.Value, reason, retryAfter))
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
func (r *Registration) Apply(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, now time.Time, certificate apigen.AcmeIssuedCertificate) error {
	issued := r.attempt
	issued.State = stateIssued
	issued.Certificate = apigen.Some(certificate)
	if err := update(ctx, q, u, now, issued); err != nil {
		return err
	}
	return deleteAttempts(ctx, q, u, now, r.old)
}

// nodeDisconnected is the evaluation the write of a node's disconnect runs
// for the open attempts that name the node: an attempt whose initiator it is
// fails, and an attempt that waited for its ready report alone becomes ready.
func nodeDisconnected(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, now time.Time, nodeID uint64) error {
	open, err := q.OpenAcmeIssuanceAttempts(ctx)
	if err != nil {
		return err
	}
	var writes []apigen.AcmeIssuanceAttempt
	for _, row := range open {
		attempt := row.Value
		switch {
		case attempt.Initiator == nodeID:
			writes = append(writes, failed(attempt, "the initiator disconnected", now.Add(RetryDelay(attempt.Attempt))))
		case attempt.State == stateChallengePosted && slices.Contains(attempt.AnsweringNodes, nodeID):
			all, err := ready(ctx, q, &attempt)
			if err != nil {
				return err
			}
			if all {
				attempt.State = stateChallengeReady
				writes = append(writes, attempt)
			}
		}
	}
	for _, attempt := range writes {
		if err := update(ctx, q, u, now, attempt); err != nil {
			return err
		}
	}
	return nil
}

// DisconnectTrigger runs nodeDisconnected for each node a commit writes as
// not connected.
func DisconnectTrigger(ctx context.Context, q *pq.Queries, u *state.WriteUpdate) error {
	if !u.Has(apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS) {
		return nil
	}
	var nodes []uint64
	for i := range u.Mutations {
		m := &u.Mutations[i]
		if m.Type() != apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS {
			continue
		}
		e := m.Entity()
		if e == nil || e.Value.NodeStatus == nil || e.Value.NodeStatus.IsConnected {
			continue
		}
		nodes = append(nodes, m.EntityID())
	}
	for _, node := range nodes {
		if err := nodeDisconnected(ctx, q, u, time.Now(), node); err != nil {
			return err
		}
	}
	return nil
}

// DeleteHostname deletes every attempt of a hostname. inlockValidate runs
// under the write lock before anything is written.
// DeleteHostname deletes every attempt of a hostname inside a commit.
func DeleteHostname(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, now time.Time, hostname string) error {
	rows, err := q.AcmeIssuanceAttemptsOfHostname(ctx, hostname)
	if err != nil {
		return err
	}
	ids := make([]uint64, 0, len(rows))
	for _, row := range rows {
		ids = append(ids, row.AttemptID)
	}
	return deleteAttempts(ctx, q, u, now, ids)
}
