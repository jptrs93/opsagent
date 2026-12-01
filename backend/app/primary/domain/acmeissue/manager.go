// Package acmeissue records the ACME issuance attempts of the hostnames that
// routes claim. The primary decides that a hostname needs a certificate and
// names the node that obtains it. It opens no order and holds no account.
package acmeissue

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"slices"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const (
	certSecretPrefix       = secrets.InternalPrefix + "acme.cert."
	legacyCertSecretPrefix = "acme.cert."
	idleInterval           = 12 * time.Hour
	lockedInterval         = time.Minute
)

var (
	ErrInvalidCertificate = errors.New("the certificate is not for the hostname of the attempt or does not match its key")
	errStillClaimed       = errors.New("the hostname is claimed")
	errAlreadyConverted   = errors.New("the hostname has an attempt")
)

// CertSecretName names the internal secret that holds the certificate and
// key of a hostname.
func CertSecretName(hostname string) string {
	return certSecretPrefix + hostname
}

type Manager struct {
	Store   *state.Service
	Secrets *secrets.Manager
	// NodeID is the primary's own node. A certificate carried over from the
	// primary's own ACME account names it as the initiator.
	NodeID   uint64
	Settings func() apigen.ClusterSettings
	Now      func() time.Time
}

func relevant(u *state.WriteUpdate) bool {
	return u.Has(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT) ||
		u.Has(apigen.CoreEntityType_CORE_ENTITY_INSTANCE) ||
		u.Has(apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT) ||
		u.Has(apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS) ||
		u.Has(apigen.CoreEntityType_CORE_ENTITY_NODE)
}

func (m *Manager) now() time.Time {
	if m.Now != nil {
		return m.Now()
	}
	return time.Now()
}

func (m *Manager) Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "AcmeIssue")
	updates, unsubscribe := m.Store.SubscribeUpdates()
	defer func() { unsubscribe() }()
	timer := time.NewTimer(0)
	defer timer.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case update, ok := <-updates:
			if !ok {
				slog.WarnContext(ctx, "state subscription overflowed; resubscribing")
				unsubscribe()
				updates, unsubscribe = m.Store.SubscribeUpdates()
			} else if !relevant(&update) {
				continue
			}
		case <-timer.C:
		}
		next, err := m.Reconcile(ctx)
		if err != nil {
			if ctx.Err() != nil {
				return
			}
			slog.WarnContext(ctx, "reconciling ACME attempts failed", "err", err)
			next = m.now().Add(lockedInterval)
		}
		wait := idleInterval
		if !next.IsZero() {
			wait = max(next.Sub(m.now()), time.Second)
		}
		if !timer.Stop() {
			select {
			case <-timer.C:
			default:
			}
		}
		timer.Reset(wait)
	}
}

type hostnameAttempts struct {
	last, issued, open *pq.AcmeIssuanceAttemptEvent
}

// Reconcile makes one pass over the claimed hostnames. It returns the time
// of the next pass that no commit will announce.
func (m *Manager) Reconcile(ctx context.Context) (time.Time, error) {
	now := m.now()
	var claims map[string]projection.AcmeClaim
	m.Store.View(func() { claims = m.Store.Projection().AcmeClaims() })
	q := m.Store.Queries()
	rows, err := q.ListAcmeIssuanceAttempts(ctx)
	if err != nil {
		return time.Time{}, err
	}
	byHostname := make(map[string]*hostnameAttempts)
	for _, row := range rows {
		h := byHostname[row.Value.Hostname]
		if h == nil {
			h = &hostnameAttempts{}
			byHostname[row.Value.Hostname] = h
		}
		h.last = row
		if row.Value.State == stateIssued {
			h.issued = row
		}
		if row.Value.State.Open() {
			h.open = row
		}
	}
	var next time.Time
	due := func(at time.Time) {
		if next.IsZero() || at.Before(next) {
			next = at
		}
	}
	unlocked, _ := m.Secrets.Status()
	if !unlocked && len(claims) > 0 {
		due(now.Add(lockedInterval))
	}
	_, converting := secrets.IDByNameInSpace(q, 0, secrets.LegacyAcmeAccount)
	converting = converting && unlocked
	carried := true
	for _, hostname := range slices.Sorted(maps.Keys(claims)) {
		claim := claims[hostname]
		h := byHostname[hostname]
		if h == nil {
			h = &hostnameAttempts{}
		}
		if h.open != nil {
			open := h.open
			deadline := time.UnixMilli(open.EventTime).Add(Deadline)
			switch {
			case open.Value.Method != claim.Method:
				if err := Fail(ctx, m.Store, now, open.AttemptID, "the routes of the hostname state another method", now); err != nil {
					return time.Time{}, err
				}
				due(now)
			case !now.Before(deadline):
				if err := Fail(ctx, m.Store, now, open.AttemptID, "the attempt passed its deadline", now.Add(RetryDelay(open.Value.Attempt))); err != nil {
					return time.Time{}, err
				}
				due(now.Add(RetryDelay(open.Value.Attempt)))
			default:
				due(deadline)
			}
			continue
		}
		if !unlocked {
			continue
		}
		if converting && h.last == nil {
			converted, err := m.convertLegacy(ctx, now, hostname, claim)
			if err != nil {
				slog.WarnContext(ctx, fmt.Sprintf("carrying over the certificate of %s failed", hostname), "err", err)
				carried = false
				due(now.Add(lockedInterval))
				continue
			}
			if converted {
				continue
			}
		}
		if h.issued != nil {
			certificate := h.issued.Value.Certificate.Value
			renewAt := certificate.NotAfter.Add(-certificate.NotAfter.Sub(certificate.NotBefore) / 3)
			if now.Before(renewAt) {
				due(renewAt)
				continue
			}
		}
		number, after := uint32(1), uint64(0)
		if h.last != nil && h.last.Value.State == stateFailed {
			if retryAfter := h.last.Value.Failure.Value.RetryAfter; now.Before(retryAfter) {
				due(retryAfter)
				continue
			}
			if h.last.Value.Method == claim.Method {
				number, after = h.last.Value.Attempt+1, h.last.Value.Initiator
			}
		}
		var candidates []uint64
		for _, nodeID := range claim.Publishers {
			up, err := connected(ctx, q, nodeID)
			if err != nil {
				return time.Time{}, err
			}
			if up {
				candidates = append(candidates, nodeID)
			}
		}
		if len(candidates) == 0 {
			continue
		}
		var previous uint64
		if h.issued != nil {
			previous = h.issued.Value.Initiator
		}
		initiator := chooseInitiator(candidates, after, previous)
		id, err := Create(ctx, m.Store, now, NewAttempt{Hostname: hostname, Attempt: number, Method: claim.Method, Initiator: initiator, AnsweringNodes: claim.Publishers})
		if errors.Is(err, ErrOpenAttempt) {
			continue
		}
		if err != nil {
			return time.Time{}, err
		}
		due(now.Add(Deadline))
		slog.InfoContext(ctx, fmt.Sprintf("ACME attempt %d created for %s number=%d method=%s initiator=%d", id, hostname, number, ingressplan.AcmeMethodName(claim.Method), initiator))
	}
	for _, hostname := range slices.Sorted(maps.Keys(byHostname)) {
		if _, claimed := claims[hostname]; claimed {
			continue
		}
		err := m.Secrets.DeleteInternalWith(CertSecretName(hostname), secrets.InternalWrite{
			Check: func(ctx context.Context, q *pq.Queries) error {
				if _, claimed := m.Store.Projection().AcmeClaims()[hostname]; claimed {
					return errStillClaimed
				}
				return nil
			},
			Apply: func(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, _ apigen.ValueRef, at time.Time) error {
				return DeleteHostname(ctx, q, u, at, hostname)
			},
		})
		if err != nil && !errors.Is(err, errStillClaimed) {
			return time.Time{}, err
		}
		if err == nil {
			slog.InfoContext(ctx, fmt.Sprintf("ACME attempts and certificate of %s deleted: no route claims the hostname", hostname))
		}
	}
	if converting && carried {
		if err := m.Secrets.DeleteInternalWith(secrets.LegacyAcmeAccount, secrets.InternalWrite{}); err != nil {
			return time.Time{}, err
		}
		slog.InfoContext(ctx, "the certificates the primary obtained are carried over; its ACME account key is deleted")
	}
	return next, nil
}

// chooseInitiator picks among the connected publishers of a hostname, which
// are in order of id. After a failure it is the next node after the one that
// failed. Otherwise it is the initiator of the last certificate while that
// node is a candidate, so a renewal is made under the account that holds the
// certificate.
func chooseInitiator(candidates []uint64, failed, previous uint64) uint64 {
	if failed != 0 {
		for _, id := range candidates {
			if id > failed {
				return id
			}
		}
		return candidates[0]
	}
	if slices.Contains(candidates, previous) {
		return previous
	}
	return candidates[0]
}

func parseLeaf(value []byte, hostname string) (*x509.Certificate, error) {
	pair, err := tls.X509KeyPair(value, value)
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrInvalidCertificate, err)
	}
	leaf, err := x509.ParseCertificate(pair.Certificate[0])
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrInvalidCertificate, err)
	}
	if err := leaf.VerifyHostname(hostname); err != nil {
		return nil, fmt.Errorf("%w: %v", ErrInvalidCertificate, err)
	}
	return leaf, nil
}

// Register stores the certificate the initiator of an attempt obtained and
// writes the attempt as issued, in one commit. The secret is the internal
// secret of the hostname: created for its first certificate, and given a new
// version after that.
func Register(ctx context.Context, store *state.Service, secretsMgr *secrets.Manager, nodeID, attemptID uint64, chainPEM, keyPEM []byte) error {
	row, err := attemptByID(ctx, store.Queries(), attemptID)
	if err != nil {
		return err
	}
	hostname := row.Value.Hostname
	value := slices.Concat(chainPEM, []byte("\n"), keyPEM)
	leaf, err := parseLeaf(value, hostname)
	if err != nil {
		return err
	}
	var registration *Registration
	_, err = secretsMgr.SetInternalWith(CertSecretName(hostname), value, secrets.InternalWrite{
		Check: func(ctx context.Context, q *pq.Queries) error {
			var err error
			registration, err = CheckRegistration(ctx, q, nodeID, attemptID)
			return err
		},
		Apply: func(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, ref apigen.ValueRef, at time.Time) error {
			return registration.Apply(ctx, q, u, at, apigen.AcmeIssuedCertificate{Secret: ref.Secret(), NotAfter: leaf.NotAfter, NotBefore: leaf.NotBefore})
		},
	})
	return err
}

func (m *Manager) bound(ctx context.Context, q *pq.Queries, secretID uint64) (bool, error) {
	if m.Settings != nil {
		settings := m.Settings()
		for _, ref := range settings.SecretRefs() {
			if ref.Ref.Present && ref.Ref.Value.SecretID == secretID {
				return true, nil
			}
		}
	}
	live, err := nodes.ReadLiveState(ctx, q)
	if err != nil {
		return false, err
	}
	return len(deployments.RefDetails(ctx, q, live, deployments.IDSet([]uint64{secretID}), deployments.SecretRefIDs)) > 0, nil
}

// convertLegacy carries over the certificate the primary obtained for a
// hostname with its own account, before a node obtained certificates. One
// commit writes the internal secret with the same value and an issued attempt
// that refers to it, and deletes the old secret when nothing binds it.
//
// It runs only while the primary's old account key exists. The old secret is
// an ordinary one of the default space, so without that bound a user could
// plant a certificate there for a hostname that has no attempt yet.
func (m *Manager) convertLegacy(ctx context.Context, now time.Time, hostname string, claim projection.AcmeClaim) (bool, error) {
	old, ok := m.Secrets.LatestMetaByName(legacyCertSecretPrefix + hostname)
	if !ok {
		return false, nil
	}
	value, err := m.Secrets.RevealByRef(old.Ref())
	if err != nil {
		return false, nil
	}
	leaf, err := parseLeaf(value, hostname)
	if err != nil || !now.Before(leaf.NotAfter) {
		return false, nil
	}
	deleteOld := false
	_, err = m.Secrets.SetInternalWith(CertSecretName(hostname), value, secrets.InternalWrite{
		Check: func(ctx context.Context, q *pq.Queries) error {
			existing, err := q.AcmeIssuanceAttemptsOfHostname(ctx, hostname)
			if err != nil {
				return err
			}
			if len(existing) > 0 {
				return errAlreadyConverted
			}
			bound, err := m.bound(ctx, q, old.SecretID)
			deleteOld = !bound
			return err
		},
		Apply: func(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, ref apigen.ValueRef, at time.Time) error {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT)
			if err != nil {
				return err
			}
			attempt := apigen.AcmeIssuanceAttempt{
				ID:             id,
				Hostname:       hostname,
				Attempt:        1,
				Method:         claim.Method,
				Initiator:      m.NodeID,
				AnsweringNodes: []uint64{m.NodeID},
				State:          stateIssued,
				Certificate:    apigen.Some(apigen.AcmeIssuedCertificate{Secret: ref.Secret(), NotAfter: leaf.NotAfter, NotBefore: leaf.NotBefore}),
			}
			if err := q.Apply(ctx, u, pq.AcmeIssuanceAttemptMutation(meta(u, at, apigen.AuthzVerb_AUTHZ_VERB_CREATE), id, attempt)); err != nil {
				return err
			}
			if !deleteOld {
				return nil
			}
			return secrets.DeleteInCommit(ctx, q, u, at, old.SecretID)
		},
	})
	if errors.Is(err, errAlreadyConverted) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	if deleteOld {
		m.Secrets.Forget(old.SecretID)
		slog.InfoContext(ctx, fmt.Sprintf("certificate of %s carried over to %s; the old secret %s is deleted", hostname, CertSecretName(hostname), legacyCertSecretPrefix+hostname))
	} else {
		slog.WarnContext(ctx, fmt.Sprintf("certificate of %s carried over to %s; the old secret %s is bound by a deployment or a setting and stays", hostname, CertSecretName(hostname), legacyCertSecretPrefix+hostname))
	}
	return true, nil
}

// Local is the primary's own node reporting on an attempt. It makes the
// writes a worker's report makes, with no cluster call.
type Local struct {
	Store   *state.Service
	Secrets *secrets.Manager
	NodeID  uint64
}

func (l Local) ReportChallenge(ctx context.Context, attemptID uint64, token, keyAuthorization string) error {
	return PostChallenge(ctx, l.Store, time.Now(), l.NodeID, attemptID, apigen.AcmeChallengeAnswer{Token: token, KeyAuthorization: keyAuthorization})
}

func (l Local) ReportReady(ctx context.Context, attemptID uint64) error {
	return ReportReady(ctx, l.Store, time.Now(), l.NodeID, attemptID)
}

func (l Local) RegisterCertificate(ctx context.Context, attemptID uint64, chainPEM, keyPEM []byte) error {
	return Register(ctx, l.Store, l.Secrets, l.NodeID, attemptID, chainPEM, keyPEM)
}

func (l Local) ReportFailure(ctx context.Context, attemptID uint64, reason string) error {
	return ReportFailure(ctx, l.Store, time.Now(), l.NodeID, attemptID, reason)
}
