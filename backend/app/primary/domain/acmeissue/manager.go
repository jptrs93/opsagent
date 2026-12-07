// Package acmeissue records the ACME issuance attempts of the hostnames that
// routes claim. The primary decides that a hostname needs a certificate and
// names the node that obtains it. It opens no order and holds no account.
package acmeissue

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"slices"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeattempts"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const (
	idleInterval   = 12 * time.Hour
	lockedInterval = time.Minute
)

type Manager struct {
	Store   *state.Engine
	Secrets *secrets.Manager
	Now     func() time.Time
	// afterRead runs in a pass once it has read the attempts, in a test
	// that writes between the read of a pass and its writes.
	afterRead func()
}

func relevant(c *state.Commit) (struct{}, bool) {
	b := c.Block
	return struct{}{}, b.Has(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT) ||
		b.Has(apigen.CoreEntityType_CORE_ENTITY_INSTANCE) ||
		b.Has(apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT) ||
		b.Has(apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS) ||
		b.Has(apigen.CoreEntityType_CORE_ENTITY_NODE)
}

func (m *Manager) subscribe() (chan struct{}, func()) {
	_, blocks, unsubscribe := state.Subscribe(m.Store, func() struct{} { return struct{}{} }, relevant)
	return blocks, unsubscribe
}

func (m *Manager) now() time.Time {
	if m.Now != nil {
		return m.Now()
	}
	return time.Now()
}

func (m *Manager) Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "AcmeIssue")
	blocks, unsubscribe := m.subscribe()
	defer func() { unsubscribe() }()
	timer := time.NewTimer(0)
	defer timer.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case _, ok := <-blocks:
			if !ok {
				slog.WarnContext(ctx, "state subscription overflowed; resubscribing")
				unsubscribe()
				blocks, unsubscribe = m.subscribe()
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
	if m.afterRead != nil {
		m.afterRead()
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
	for _, hostname := range slices.Sorted(maps.Keys(claims)) {
		claim := claims[hostname]
		h := byHostname[hostname]
		if h == nil {
			h = &hostnameAttempts{}
		}
		if h.open != nil {
			open := h.open
			deadline := time.UnixMilli(open.Meta.Acceptance.Time).Add(apigen.AcmeAttemptDeadline)
			reason, retryAfter := "", now
			switch {
			case open.Value.Method != claim.Method:
				reason = "the routes of the hostname state another method"
			case !now.Before(deadline):
				reason, retryAfter = "the attempt passed its deadline", now.Add(apigen.AcmeRetryDelay(open.Value.Attempt))
			default:
				due(deadline)
				continue
			}
			// An attempt that was written since this pass read it is not
			// the attempt the decision was made on: its deadline counts
			// from that write, and it may be closed. The next pass reads it
			// again.
			err := Fail(ctx, m.Store, open, reason, retryAfter)
			if errors.Is(err, state.ErrVersion) {
				slog.InfoContext(ctx, fmt.Sprintf("ACME attempt %d of %s was written since it was read; it is read again", open.AttemptID, hostname))
				due(now)
				continue
			}
			if err != nil {
				return time.Time{}, err
			}
			due(retryAfter)
			continue
		}
		if !unlocked {
			continue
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
			up, err := acmeattempts.Connected(ctx, q, nodeID)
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
		id, err := Create(ctx, m.Store, NewAttempt{Hostname: hostname, Attempt: number, Method: claim.Method, Initiator: initiator, AnsweringNodes: claim.Publishers})
		if errors.Is(err, ErrOpenAttempt) {
			continue
		}
		if err != nil {
			return time.Time{}, err
		}
		due(now.Add(apigen.AcmeAttemptDeadline))
		slog.InfoContext(ctx, fmt.Sprintf("ACME attempt %d created for %s number=%d method=%s initiator=%d", id, hostname, number, ingressplan.AcmeMethodName(claim.Method), initiator))
	}
	// A hostname that no route claims keeps its certificate and its
	// attempts: a route that claims it again is served the certificate it
	// has. An attempt that is open is closed, since no node answers it.
	for _, hostname := range slices.Sorted(maps.Keys(byHostname)) {
		open := byHostname[hostname].open
		if _, claimed := claims[hostname]; claimed || open == nil {
			continue
		}
		err := Fail(ctx, m.Store, open, "no route claims the hostname", now)
		if errors.Is(err, state.ErrVersion) {
			due(now)
			continue
		}
		if err != nil {
			return time.Time{}, err
		}
		slog.InfoContext(ctx, fmt.Sprintf("ACME attempt %d of %s closed: no route claims the hostname", open.AttemptID, hostname))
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
