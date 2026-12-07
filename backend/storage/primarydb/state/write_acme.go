package state

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	acmeAttemptT        = apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT
	acmeRequested       = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED
	acmeChallengePosted = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED
	acmeChallengeReady  = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY
	acmeFailed          = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
	acmeIssued          = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED
)

var (
	// ErrAcmeFailureShape refuses a write of the group that is not one
	// update of an attempt to the state failed.
	ErrAcmeFailureShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ACME_FAILURE_SHAPE, errors.New("the write is not one update of an ACME attempt to the state failed"))
	// ErrAcmeFailureChangesMore refuses a failure that changes another
	// field of the attempt than its state and its failure.
	ErrAcmeFailureChangesMore = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ACME_FAILURE_CHANGES_MORE, errors.New("the failure changes more of the attempt than its state and its failure"))
	// ErrAcmeAttemptClosed refuses the failure of an attempt that is issued
	// or failed.
	ErrAcmeAttemptClosed = errors.New("the ACME attempt is closed")
	// ErrNoSuchAttempt refuses the write of an attempt the state does not
	// hold, or that does not name the node that writes.
	ErrNoSuchAttempt = errors.New("the ACME attempt does not exist")
	// ErrAcmeReportShape refuses a write of the group that is not one
	// update of an attempt.
	ErrAcmeReportShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ACME_REPORT_SHAPE, errors.New("the write is not one update of an ACME attempt"))
	// ErrAcmeReportChangesMore refuses an update that is not one report of
	// the node on the attempt as the state holds it.
	ErrAcmeReportChangesMore = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ACME_REPORT_CHANGES_MORE, errors.New("the update is not one report of the node on the ACME attempt"))
	// ErrAcmeReportRetryTooLate refuses a failure whose retry time is
	// later than the deadline of the attempt and the delay of its number.
	ErrAcmeReportRetryTooLate = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ACME_REPORT_RETRY_TOO_LATE, errors.New("the retry time of the failure is later than the deadline of the ACME attempt and the delay of its number"))
	// ErrNotInitiator refuses the challenge, the failure or the certificate
	// of an attempt that a node other than its initiator states.
	ErrNotInitiator = errors.New("the node is not the initiator of the ACME attempt")
	// ErrAcmeCertificateShape refuses a write of the group that is not a
	// secret that states its value and an update of an attempt to the state
	// issued.
	ErrAcmeCertificateShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_SHAPE, errors.New("the write is not a secret that states its value and an update of an ACME attempt to the state issued"))
	// ErrAcmeCertificateChangesMore refuses a secret that is not the
	// internal secret of the hostname of the attempt, an update that changes
	// more of the attempt than its state and its certificate, and a
	// certificate that does not name the version of the secret the write
	// makes.
	ErrAcmeCertificateChangesMore = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_CHANGES_MORE, errors.New("the write is not the certificate of the ACME attempt in the internal secret of its hostname"))
	// ErrAcmeCertificateInvalid refuses a value that is not a certificate
	// chain for the hostname of the attempt with the key of its leaf, and a
	// validity that is not that of the leaf.
	ErrAcmeCertificateInvalid = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_INVALID, errors.New("the value is not a certificate for the hostname of the ACME attempt with its key and its validity"))
	// ErrSecretsLocked refuses a write that states the value of a secret
	// while the secrets store is locked.
	ErrSecretsLocked = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_SECRETS_LOCKED, errors.New("the secrets store is locked"))
)

// SecretSealer seals the value a write states of a secret under the key of
// the secrets store, bound to the id of the secret. It reports false while
// the store is locked. The engine calls it inside the operation, once the id
// of a secret that the write creates is known.
type SecretSealer func(secretID uint64, value []byte) (apigen.SealedSecret, bool)

// SetSecretSealer gives the engine the seal of the secrets store.
func (s *Engine) SetSecretSealer(seal SecretSealer) { s.sealSecret.Store(&seal) }

// acmeAttemptUpdate is the shape of a write of count mutations whose last is
// an update of an ACME issuance attempt, with the value laws of the attempt
// it states. shape is the rule of the group that a write of another shape
// breaks.
func acmeAttemptUpdate(op Operation, count int, shape error) (*Change, apigen.AcmeIssuanceAttempt, error) {
	var stated apigen.AcmeIssuanceAttempt
	if len(op.Mutations) == 0 {
		return nil, stated, refused(malformed(apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS))
	}
	index := min(count, len(op.Mutations)) - 1
	m := &op.Mutations[index]
	c := &Change{Index: index, Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
	if len(op.Mutations) != count || c.Type != acmeAttemptT || c.Kind != pq.Update {
		return nil, stated, c.refuse(shape)
	}
	if c.ID == 0 || c.Version < 2 {
		return nil, stated, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
	}
	if c.After == nil || c.After.Value.AcmeIssuanceAttempt == nil || c.After.Value.AcmeIssuanceAttempt.ID != c.ID {
		return nil, stated, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
	}
	if err := valueRefusal(c); err != nil {
		return nil, stated, err
	}
	return c, *c.After.Value.AcmeIssuanceAttempt, nil
}

// sameAttempt reports whether the attempt a write states is want.
func sameAttempt(c *Change, want apigen.AcmeIssuanceAttempt) bool {
	entity := apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AcmeIssuanceAttempt: &want}}
	return bytes.Equal(entity.EncodeUnchecked(), c.After.EncodeUnchecked())
}

// acmeAttemptFailure is the pathway of the operation group of the failure
// of an ACME issuance attempt, which the primary decides: the attempt ran
// past its deadline, or the routes of its hostname state another method. The
// write is one update that states the attempt as the state holds it, with
// the state failed and a failure. The primary's node alone writes it. The
// author read the attempt before it stated the write, so an attempt that a
// node wrote since then is at another version, and the write is refused as
// stale.
func (s *Engine) acmeAttemptFailure(op Operation) (pathway, error) {
	c, stated, err := acmeAttemptUpdate(op, 1, ErrAcmeFailureShape)
	if err != nil {
		return nil, err
	}
	m := &op.Mutations[0]
	if stated.State != acmeFailed {
		return nil, c.refuse(ErrAcmeFailureShape)
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		if op.Author.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE || op.Author.ID != s.self {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		held, err := q.GetAcmeIssuanceAttempt(ctx, c.ID)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, c.refuse(apigen.NoAccess(m.Verb(), apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrNoSuchAttempt))
		}
		if err != nil {
			return nil, err
		}
		if c.Version != held.Meta.Authorship.Version+1 {
			return nil, c.refuse(ErrVersion)
		}
		if !held.Value.State.Open() {
			return nil, c.refuse(apigen.Breaks(apigen.LawAcmeIssuanceStateTransitions, ErrAcmeAttemptClosed, apigen.At{}.F(7)))
		}
		failed := held.Value
		failed.State, failed.Failure = stated.State, stated.Failure
		if !sameAttempt(c, failed) {
			return nil, c.refuse(ErrAcmeFailureChangesMore)
		}
		return b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(pq.Update, c.ID, stated)), nil
	}, nil
}

// acmeAttemptReport is the pathway of the operation group of the reports a
// node states of an ACME issuance attempt that names it. The write is one
// update that states the attempt as the state holds it with one report:
//
//   - the challenge: the initiator of a requested attempt states the state
//     challenge posted and the challenge;
//   - the ready entry: an answering node of an attempt whose challenge is
//     posted adds its own entry to the ready reports;
//   - the failure: the initiator of an open attempt states the state failed
//     and the failure.
//
// A node reads an attempt and its version from its projection, so an
// attempt that was written since then refuses the write as stale. The
// primary writes the state challenge ready, in its own event of the block.
func (s *Engine) acmeAttemptReport(op Operation) (pathway, error) {
	c, stated, err := acmeAttemptUpdate(op, 1, ErrAcmeReportShape)
	if err != nil {
		return nil, err
	}
	m := &op.Mutations[0]
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		if op.Author.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		node := op.Author.ID
		noAccess := func(cause error) error {
			return c.refuse(apigen.NoAccess(m.Verb(), apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, cause))
		}
		row, err := q.GetAcmeIssuanceAttempt(ctx, c.ID)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, noAccess(ErrNoSuchAttempt)
		}
		if err != nil {
			return nil, err
		}
		held := row.Value
		if !slices.Contains(held.AnsweringNodes, node) {
			return nil, noAccess(ErrNoSuchAttempt)
		}
		ready := stated.State == acmeChallengePosted && held.State == acmeChallengePosted
		if !ready && held.Initiator != node {
			return nil, noAccess(ErrNotInitiator)
		}
		if c.Version != row.Meta.Authorship.Version+1 {
			return nil, c.refuse(ErrVersion)
		}
		if !held.State.Open() {
			return nil, c.refuse(apigen.Breaks(apigen.LawAcmeIssuanceStateTransitions, ErrAcmeAttemptClosed, apigen.At{}.F(7)))
		}
		if stated.State != held.State && !held.State.Follows(stated.State) {
			return nil, c.refuse(apigen.Breaks(apigen.LawAcmeIssuanceStateTransitions, ErrShape, apigen.At{}.F(7)))
		}
		want := held
		switch {
		case stated.State == acmeFailed:
			want.State, want.Failure = stated.State, stated.Failure
			latest := time.UnixMilli(row.Meta.Acceptance.Time).Add(apigen.AcmeAttemptDeadline + apigen.AcmeRetryDelay(held.Attempt))
			if stated.Failure.Value.RetryAfter.After(latest) {
				return nil, c.refuse(ErrAcmeReportRetryTooLate)
			}
		case ready:
			if n := len(stated.ReadyReports); n == len(held.ReadyReports)+1 && stated.ReadyReports[n-1].Node == node && !reportedReady(&held, node) {
				want.ReadyReports = append(slices.Clone(held.ReadyReports), stated.ReadyReports[n-1])
			}
		case stated.State == acmeChallengePosted && held.State == acmeRequested:
			want.State, want.Challenge = stated.State, stated.Challenge
		}
		if !sameAttempt(c, want) || sameAttempt(c, held) {
			return nil, c.refuse(ErrAcmeReportChangesMore)
		}
		return b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(pq.Update, c.ID, stated)), nil
	}, nil
}

func reportedReady(attempt *apigen.AcmeIssuanceAttempt, node uint64) bool {
	return slices.ContainsFunc(attempt.ReadyReports, func(r apigen.AcmeChallengeReadyReport) bool { return r.Node == node })
}

// acmeAttemptCertificate is the pathway of the operation group of the
// certificate of an ACME issuance attempt, which the initiator of the
// attempt states once its order has issued. The write is two mutations:
//
//   - the internal secret of the hostname of the attempt, with the
//     certificate chain and the key of its leaf as the value it states: a
//     create when the hostname has no certificate yet, and an update at the
//     next value version otherwise;
//   - an update of the attempt as the state holds it, with the state issued
//     and the certificate: the reference to the version of the secret that
//     the write makes, and the validity of the leaf. A secret that the write
//     creates is named by the placeholder of its mutation.
//
// The engine seals the value under the key of the secrets store before it
// is written, so the secret it writes holds the sealed value and not the
// one the write states.
func (s *Engine) acmeAttemptCertificate(op Operation) (pathway, error) {
	c, stated, err := acmeAttemptUpdate(op, 2, ErrAcmeCertificateShape)
	if err != nil {
		return nil, err
	}
	sm := &op.Mutations[0]
	sc := &Change{Type: sm.Type(), Kind: sm.Kind(), ID: sm.EntityID(), After: sm.Entity(), Version: sm.Header.Version}
	create := sc.Kind == pq.Create
	if sc.Type != secretT || !create && sc.Kind != pq.Update || stated.State != acmeIssued {
		return nil, sc.refuse(ErrAcmeCertificateShape)
	}
	if create != (sc.ID == 0) || create != (sc.Version == 1) || sc.Version == 0 {
		return nil, sc.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
	}
	if sc.After == nil || sc.After.Value.Secret == nil || sc.After.Value.Secret.ID != sc.ID {
		return nil, sc.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
	}
	secret := sc.After.Value.Secret
	if len(secret.Value) == 0 || secret.Sealed.Present {
		return nil, sc.refuse(ErrAcmeCertificateShape)
	}
	name := laws.AcmeCertificateSecretName(stated.Hostname)
	if secret.Fs.Key != name || secret.Fs.DirectoryID.Present || secret.SpaceID != laws.SystemSpaceID {
		return nil, sc.refuse(ErrAcmeCertificateChangesMore)
	}
	certificate := stated.Certificate.Value
	leaf, ok := deployrules.CertificateLeaf(secret.Value, stated.Hostname)
	if !ok || !certificate.NotBefore.Equal(leaf.NotBefore) || !certificate.NotAfter.Equal(leaf.NotAfter) {
		return nil, sc.refuse(ErrAcmeCertificateInvalid)
	}
	m := &op.Mutations[1]
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		if op.Author.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		node := op.Author.ID
		noAccess := func(cause error) error {
			return c.refuse(apigen.NoAccess(m.Verb(), apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, cause))
		}
		row, err := q.GetAcmeIssuanceAttempt(ctx, c.ID)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, noAccess(ErrNoSuchAttempt)
		}
		if err != nil {
			return nil, err
		}
		held := row.Value
		if !slices.Contains(held.AnsweringNodes, node) {
			return nil, noAccess(ErrNoSuchAttempt)
		}
		if held.Initiator != node {
			return nil, noAccess(ErrNotInitiator)
		}
		if c.Version != row.Meta.Authorship.Version+1 {
			return nil, c.refuse(ErrVersion)
		}
		if !held.State.Open() {
			return nil, c.refuse(apigen.Breaks(apigen.LawAcmeIssuanceStateTransitions, ErrAcmeAttemptClosed, apigen.At{}.F(7)))
		}
		if !held.State.Follows(acmeIssued) {
			return nil, c.refuse(apigen.Breaks(apigen.LawAcmeIssuanceStateTransitions, ErrShape, apigen.At{}.F(7)))
		}
		issued := held
		issued.State, issued.Certificate = acmeIssued, stated.Certificate
		if !sameAttempt(c, issued) {
			return nil, c.refuse(ErrAcmeCertificateChangesMore)
		}
		// The secret is the one the hostname has, at its next value
		// version, and a new one when it has none.
		id, made := apigen.PlaceholderID(sc.Index), uint32(1)
		key, err := q.LookupValueKey(ctx, laws.SystemSpaceID, 0, name)
		exists := err == nil && key.Kind == secretT
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return nil, err
		}
		if exists {
			cur, err := q.GetSecretRowByID(ctx, key.ID)
			if err != nil {
				return nil, err
			}
			id, made = key.ID, cur.ValueVersion+1
		}
		if create == exists || !create && sc.ID != id {
			return nil, sc.refuse(ErrAcmeCertificateChangesMore)
		}
		if sc.Version != made {
			return nil, sc.refuse(ErrVersion)
		}
		if certificate.Secret.SecretID != id || certificate.Secret.Version != made {
			return nil, c.refuse(ErrAcmeCertificateChangesMore)
		}
		kind := pq.Update
		if create {
			kind = pq.Create
			if id, err = q.PeekEntityID(ctx, secretT); err != nil {
				return nil, err
			}
		}
		seal := s.sealSecret.Load()
		if seal == nil {
			return nil, sc.refuse(ErrSecretsLocked)
		}
		sealed, unlocked := (*seal)(id, secret.Value)
		if !unlocked {
			return nil, sc.refuse(ErrSecretsLocked)
		}
		clear(secret.Value)
		issued.Certificate.Value.Secret.SecretID = id
		return b.Apply(ctx,
			pq.SecretMutation(kind, id, apigen.Secret{Fs: apigen.SecretFs{Key: name}, SpaceID: laws.SystemSpaceID, Sealed: apigen.Some(sealed)}),
			pq.AcmeIssuanceAttemptMutation(pq.Update, c.ID, issued)), nil
	}, nil
}

// SupersededAcmeAttempts is the attempts of a hostname that a write of one
// of them makes old: every attempt but the newest and the last one issued.
func SupersededAcmeAttempts(existing []*pq.AcmeIssuanceAttemptEvent, written apigen.AcmeIssuanceAttempt) []uint64 {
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
		if a.State == acmeIssued {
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

// attemptsSuperseded is the rule of the primary on the attempts an operation
// wrote as issued: the attempts of the hostname that the certificate makes
// old are deleted. It runs in the events of the primary, after the events
// of the operation.
func (s *Engine) attemptsSuperseded(ctx context.Context, q *pq.Queries, b *Block, written []apigen.Applied) {
	for i := range written {
		m := &written[i].Mutation
		if m.Type() != acmeAttemptT || m.Kind() == pq.Delete {
			continue
		}
		attempt := *m.Entity().Value.AcmeIssuanceAttempt
		attempt.ID = m.EntityID()
		if attempt.State != acmeIssued {
			continue
		}
		existing, err := q.AcmeIssuanceAttemptsOfHostname(ctx, attempt.Hostname)
		if err != nil {
			panic(err)
		}
		for _, id := range SupersededAcmeAttempts(existing, attempt) {
			b.Apply(ctx, pq.DeleteMutation(acmeAttemptT, id))
		}
	}
}

// ChallengeReady reports whether every connected answering node of the
// attempt has an entry in its ready reports.
func ChallengeReady(ctx context.Context, q *pq.Queries, attempt *apigen.AcmeIssuanceAttempt) bool {
	for _, node := range attempt.AnsweringNodes {
		if reportedReady(attempt, node) {
			continue
		}
		if nodeConnected(ctx, q, node) {
			return false
		}
	}
	return true
}

// challengesReady is the rule of the primary on the attempts an operation
// wrote: an attempt whose challenge is posted, and whose every connected
// answering node has reported, is written as challenge ready. It runs in the
// events of the primary, after the events of the operation.
func (s *Engine) challengesReady(ctx context.Context, q *pq.Queries, b *Block, written []apigen.Applied) {
	for i := range written {
		m := &written[i].Mutation
		if m.Type() != acmeAttemptT || m.Kind() == pq.Delete {
			continue
		}
		attempt := *m.Entity().Value.AcmeIssuanceAttempt
		attempt.ID = m.EntityID()
		if attempt.State != acmeChallengePosted || !ChallengeReady(ctx, q, &attempt) {
			continue
		}
		attempt.State = acmeChallengeReady
		b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(pq.Update, attempt.ID, attempt))
	}
}
