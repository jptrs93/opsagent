package acmenode

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"encoding/pem"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"net/url"
	"os"
	"slices"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/laws"
	"golang.org/x/crypto/acme"
)

const (
	AccountKeyFileName = "acme_account.key"
	DirectoryEnv       = "OPENDEPLOY_ACME_DIRECTORY"

	reportTimeout  = 15 * time.Second
	reportInterval = 10 * time.Second
)

// The values are those of AcmeFailureReason in the specification.
type Reason uint8

const (
	Unknown Reason = iota + 1
	HostnameUnclaimed
	PublisherChanged
	DeadlineExceeded
	InitiatorDisconnected
	OrderLost
	CaUnreachable
	RateLimited
	OrderRefused
	ChallengeNotOffered
	ValidationFailed
)

var reasonNames = [...]string{"", "Unknown", "HostnameUnclaimed", "PublisherChanged", "DeadlineExceeded", "InitiatorDisconnected", "OrderLost", "CaUnreachable", "RateLimited", "OrderRefused", "ChallengeNotOffered", "ValidationFailed"}

func (r Reason) String() string { return reasonNames[r] }

func caReason(err error) Reason {
	var authorization *acme.AuthorizationError
	var order *acme.OrderError
	var problem *acme.Error
	var transport *url.Error
	switch {
	case errors.As(err, &authorization):
		return ValidationFailed
	case errors.As(err, &order):
		return OrderRefused
	case errors.As(err, &problem):
		if _, limited := acme.RateLimit(problem); limited {
			return RateLimited
		}
		if problem.StatusCode >= http.StatusInternalServerError {
			return CaUnreachable
		}
		return OrderRefused
	case errors.As(err, &transport):
		return CaUnreachable
	}
	return Unknown
}

// Primary is what a node states its writes to. Write answers with the
// refusal of a write the primary refused, and nil for a write it made.
type Primary interface {
	Write(ctx context.Context, write *apigen.WriteRequest) (*apigen.OperationError, error)
}

// errNoReport is the answer of a report that the attempt, as the node holds
// it now, no longer takes.
var errNoReport = errors.New("the attempt no longer takes this report")

// report states one report on an attempt: an update of the attempt as the
// node holds it, with what change makes of it, at the version after the one
// the node holds. An attempt that was written since the node read it refuses
// the write as stale, and the report is made again on the attempt the next
// frame of the projection brings. change returns errNoReport when that
// attempt no longer takes the report.
func (n *Node) report(ctx context.Context, attemptID uint64, change func(*apigen.AcmeIssuanceAttempt) error) error {
	return n.write(ctx, attemptID, func(_ State, attempt apigen.AcmeIssuanceAttempt, version uint32) (*apigen.WriteRequest, error) {
		if err := change(&attempt); err != nil {
			return nil, err
		}
		return &apigen.WriteRequest{
			OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT,
			Mutations:        []apigen.Mutation{apigen.AcmeIssuanceAttemptUpdateOf(version+1, attempt)},
		}, nil
	})
}

// write states one write on an attempt, which build makes of the attempt
// and its version as the node holds them. A write the primary refuses as
// stale is made again on what the next frame of the projection brings.
func (n *Node) write(ctx context.Context, attemptID uint64, build func(state State, attempt apigen.AcmeIssuanceAttempt, version uint32) (*apigen.WriteRequest, error)) error {
	updates, unsubscribe := n.Holder.Subscribe()
	defer unsubscribe()
	for {
		state := n.Holder.Get()
		index := slices.IndexFunc(state.Attempts, func(a apigen.AcmeIssuanceAttempt) bool { return a.ID == attemptID })
		if index < 0 || !state.Live {
			return errNoReport
		}
		write, err := build(state, state.Attempts[index], state.Versions[attemptID])
		if err != nil {
			return err
		}
		refused, err := n.Primary.Write(ctx, write)
		if err != nil {
			return err
		}
		if refused == nil {
			return nil
		}
		if refused.Rejection.Value.Stale == nil {
			return fmt.Errorf("the primary refused the write: %+v", refused.Rejection.Value)
		}
		select {
		case <-updates:
		case <-ctx.Done():
			return ctx.Err()
		}
	}
}

// reportCertificate states the certificate of an attempt: the internal
// secret of its hostname with the chain and the key of the leaf as the value
// the write states, and the attempt as issued with the reference to that
// version of the secret and the validity of the leaf. A hostname that has a
// certificate has its secret, which the write gives its next version. The
// secret of a first certificate is created, and the attempt names it by the
// placeholder of its mutation.
func (n *Node) reportCertificate(ctx context.Context, attemptID uint64, chainPEM, keyPEM []byte) error {
	block, _ := pem.Decode(chainPEM)
	if block == nil {
		return errors.New("the order returned no certificate")
	}
	leaf, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		return fmt.Errorf("parsing the certificate of the order: %w", err)
	}
	return n.write(ctx, attemptID, func(state State, attempt apigen.AcmeIssuanceAttempt, version uint32) (*apigen.WriteRequest, error) {
		secret := apigen.Secret{
			Fs:    apigen.SecretFs{Key: laws.AcmeCertificateSecretName(attempt.Hostname)},
			Value: slices.Concat(chainPEM, []byte("\n"), keyPEM),
		}
		kind, ref := apigen.MutationKind_MUTATION_KIND_CREATE, apigen.SecretRef{SecretID: apigen.PlaceholderID(0), Version: 1}
		if held, ok := Bindings(state.Attempts)[attempt.Hostname]; ok {
			secret.ID = held.ID
			kind, ref = apigen.MutationKind_MUTATION_KIND_UPDATE, apigen.SecretRef{SecretID: held.ID, Version: held.Version + 1}
		}
		attempt.State = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED
		attempt.Certificate = apigen.Some(apigen.AcmeIssuedCertificate{Secret: ref, NotAfter: leaf.NotAfter, NotBefore: leaf.NotBefore})
		return &apigen.WriteRequest{
			OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_CERTIFICATE,
			Mutations: []apigen.Mutation{
				apigen.SecretValueMutationOf(kind, ref.Version, secret),
				apigen.AcmeIssuanceAttemptUpdateOf(version+1, attempt),
			},
		}, nil
	})
}

func (n *Node) reportChallenge(ctx context.Context, attemptID uint64, answer apigen.AcmeChallengeAnswer) error {
	return n.report(ctx, attemptID, func(a *apigen.AcmeIssuanceAttempt) error {
		if a.State != apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED {
			return errNoReport
		}
		a.State, a.Challenge = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED, apigen.Some(answer)
		return nil
	})
}

// DirectoryURL is the directory of the CA a node orders from.
func DirectoryURL() string {
	if directory := os.Getenv(DirectoryEnv); directory != "" {
		return directory
	}
	return acme.LetsEncryptURL
}

type run struct {
	cancel context.CancelFunc
	ready  chan struct{}
	once   sync.Once
}

func (r *run) setReady() { r.once.Do(func() { close(r.ready) }) }

// Node acts on the attempts of a node's projection. It starts nothing of its
// own: what it does for an attempt is a function of the attempt's state.
type Node struct {
	NodeID         uint64
	Holder         *Holder
	Primary        Primary
	DirectoryURL   string
	AccountKeyPath string
	HTTPClient     *http.Client

	mu        sync.Mutex
	served    map[uint64]struct{}
	wake      chan struct{}
	runs      map[uint64]*run
	readySent map[uint64]time.Time
	client    *acme.Client
}

// Served records the attempts whose answers the proxy state file holds.
func (n *Node) Served(ids []uint64) {
	n.mu.Lock()
	n.served = make(map[uint64]struct{}, len(ids))
	for _, id := range ids {
		n.served[id] = struct{}{}
	}
	wake := n.wake
	n.mu.Unlock()
	if wake != nil {
		select {
		case wake <- struct{}{}:
		default:
		}
	}
}

func (n *Node) Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "AcmeNode")
	n.mu.Lock()
	n.wake = make(chan struct{}, 1)
	n.runs = make(map[uint64]*run)
	n.readySent = make(map[uint64]time.Time)
	wake := n.wake
	n.mu.Unlock()
	updates, unsubscribe := n.Holder.Subscribe()
	defer unsubscribe()
	ticker := time.NewTicker(reportInterval)
	defer ticker.Stop()
	for {
		n.step(ctx)
		select {
		case <-ctx.Done():
			n.stopRuns()
			return
		case <-updates:
		case <-wake:
		case <-ticker.C:
		}
	}
}

func (n *Node) stopRuns() {
	n.mu.Lock()
	defer n.mu.Unlock()
	for id, r := range n.runs {
		if r.cancel != nil {
			r.cancel()
		}
		delete(n.runs, id)
	}
}

func (n *Node) step(ctx context.Context) {
	state := n.Holder.Get()
	if !state.Live {
		n.stopRuns()
		return
	}
	open := make(map[uint64]struct{})
	for i := range state.Attempts {
		a := state.Attempts[i]
		if !a.State.Open() {
			continue
		}
		open[a.ID] = struct{}{}
		if a.State == apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED && slices.Contains(a.AnsweringNodes, n.NodeID) && !reported(&a, n.NodeID) {
			n.reportReady(ctx, a.ID)
		}
		if a.Initiator != n.NodeID {
			continue
		}
		n.mu.Lock()
		r := n.runs[a.ID]
		switch {
		case r == nil && a.State == apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED:
			runCtx, cancel := context.WithCancel(ctx)
			r = &run{cancel: cancel, ready: make(chan struct{})}
			n.runs[a.ID] = r
			go n.issue(runCtx, r, a)
		case r == nil:
			n.runs[a.ID] = &run{}
			go n.fail(ctx, a.ID, OrderLost, errors.New("the initiator holds no order for this attempt"))
		case a.State == apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY && r.ready != nil:
			r.setReady()
		}
		n.mu.Unlock()
	}
	n.mu.Lock()
	for id, r := range n.runs {
		if _, ok := open[id]; ok {
			continue
		}
		if r.cancel != nil {
			r.cancel()
		}
		delete(n.runs, id)
	}
	for id := range n.readySent {
		if _, ok := open[id]; !ok {
			delete(n.readySent, id)
		}
	}
	n.mu.Unlock()
}

func reported(a *apigen.AcmeIssuanceAttempt, nodeID uint64) bool {
	return slices.ContainsFunc(a.ReadyReports, func(r apigen.AcmeChallengeReadyReport) bool { return r.Node == nodeID })
}

func (n *Node) reportReady(ctx context.Context, attemptID uint64) {
	n.mu.Lock()
	_, served := n.served[attemptID]
	sent, tried := n.readySent[attemptID]
	if !served || (tried && time.Since(sent) < reportInterval) {
		n.mu.Unlock()
		return
	}
	n.readySent[attemptID] = time.Now()
	n.mu.Unlock()
	reportCtx, cancel := context.WithTimeout(ctx, reportTimeout)
	defer cancel()
	err := n.report(reportCtx, attemptID, func(a *apigen.AcmeIssuanceAttempt) error {
		if a.State != apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED || reported(a, n.NodeID) {
			return errNoReport
		}
		a.ReadyReports = append(slices.Clone(a.ReadyReports), apigen.AcmeChallengeReadyReport{Node: n.NodeID, Time: time.UnixMilli(time.Now().UnixMilli())})
		return nil
	})
	if err != nil && !errors.Is(err, errNoReport) {
		slog.WarnContext(ctx, fmt.Sprintf("reporting that the answer of ACME attempt %d is served failed", attemptID), "err", err)
	}
}

func (n *Node) fail(ctx context.Context, attemptID uint64, reason Reason, cause error) {
	slog.WarnContext(ctx, fmt.Sprintf("ACME attempt %d failed reason=%s", attemptID, reason), "err", cause)
	reportCtx, cancel := context.WithTimeout(ctx, reportTimeout)
	defer cancel()
	err := n.report(reportCtx, attemptID, func(a *apigen.AcmeIssuanceAttempt) error {
		if !a.State.Open() {
			return errNoReport
		}
		a.State = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
		a.Failure = apigen.Some(apigen.AcmeIssuanceFailure{Reason: uint32(reason), RetryAfter: time.UnixMilli(time.Now().Add(apigen.AcmeRetryDelay(a.Attempt)).UnixMilli())})
		return nil
	})
	if err != nil && !errors.Is(err, errNoReport) {
		slog.WarnContext(ctx, fmt.Sprintf("reporting the failure of ACME attempt %d failed", attemptID), "err", err)
	}
}

func challengeType(method apigen.AcmeChallenge) string {
	if method == apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01 {
		return "tls-alpn-01"
	}
	return "http-01"
}

// issue runs the order of one attempt. ctx ends when the attempt is closed or
// the session that delivered it ends, and nothing is reported then: the
// primary has already closed the attempt.
func (n *Node) issue(ctx context.Context, r *run, attempt apigen.AcmeIssuanceAttempt) {
	chain, key, reason, err := n.order(ctx, r, attempt)
	if err == nil {
		reason, err = Unknown, n.reportCertificate(ctx, attempt.ID, chain, key)
	}
	if err == nil {
		slog.InfoContext(ctx, fmt.Sprintf("ACME certificate registered for %s attempt=%d", attempt.Hostname, attempt.ID))
		return
	}
	if ctx.Err() != nil {
		return
	}
	n.fail(ctx, attempt.ID, reason, err)
}

func (n *Node) order(ctx context.Context, r *run, attempt apigen.AcmeIssuanceAttempt) ([]byte, []byte, Reason, error) {
	client, reason, err := n.acmeClient(ctx)
	if err != nil {
		return nil, nil, reason, err
	}
	order, err := client.AuthorizeOrder(ctx, acme.DomainIDs(attempt.Hostname))
	if err != nil {
		return nil, nil, caReason(err), fmt.Errorf("opening the order: %w", err)
	}
	want := challengeType(attempt.Method)
	for _, authzURL := range order.AuthzURLs {
		authz, err := client.GetAuthorization(ctx, authzURL)
		if err != nil {
			return nil, nil, caReason(err), fmt.Errorf("reading the authorisation: %w", err)
		}
		if authz.Status == acme.StatusValid {
			continue
		}
		index := slices.IndexFunc(authz.Challenges, func(c *acme.Challenge) bool { return c.Type == want })
		if index < 0 {
			return nil, nil, ChallengeNotOffered, fmt.Errorf("the CA offers no %s challenge", want)
		}
		challenge := authz.Challenges[index]
		keyAuthorization, err := client.HTTP01ChallengeResponse(challenge.Token)
		if err != nil {
			return nil, nil, Unknown, err
		}
		if !apigen.IsAcmeToken(challenge.Token) || !apigen.IsAcmeKeyAuthorization(keyAuthorization) {
			return nil, nil, Unknown, errors.New("the token of the challenge is not in the form of an ACME token")
		}
		if err := n.reportChallenge(ctx, attempt.ID, apigen.AcmeChallengeAnswer{Token: challenge.Token, KeyAuthorization: keyAuthorization}); err != nil {
			return nil, nil, Unknown, fmt.Errorf("reporting the challenge: %w", err)
		}
		select {
		case <-r.ready:
		case <-ctx.Done():
			return nil, nil, Unknown, ctx.Err()
		}
		if _, err := client.Accept(ctx, challenge); err != nil {
			return nil, nil, caReason(err), fmt.Errorf("asking the CA to validate: %w", err)
		}
		if _, err := client.WaitAuthorization(ctx, authzURL); err != nil {
			return nil, nil, caReason(err), fmt.Errorf("validation: %w", err)
		}
	}
	certKey, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, nil, Unknown, err
	}
	csr, err := x509.CreateCertificateRequest(rand.Reader, &x509.CertificateRequest{DNSNames: []string{attempt.Hostname}}, certKey)
	if err != nil {
		return nil, nil, Unknown, err
	}
	chain, _, err := client.CreateOrderCert(ctx, order.FinalizeURL, csr, true)
	if err != nil {
		return nil, nil, caReason(err), fmt.Errorf("finalising the order: %w", err)
	}
	keyDER, err := x509.MarshalECPrivateKey(certKey)
	if err != nil {
		return nil, nil, Unknown, err
	}
	var chainPEM []byte
	for _, der := range chain {
		chainPEM = append(chainPEM, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der})...)
	}
	return chainPEM, pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: keyDER}), 0, nil
}

func (n *Node) acmeClient(ctx context.Context) (*acme.Client, Reason, error) {
	n.mu.Lock()
	defer n.mu.Unlock()
	if n.client != nil {
		return n.client, 0, nil
	}
	key, err := accountKey(n.AccountKeyPath)
	if err != nil {
		return nil, Unknown, fmt.Errorf("the ACME account key: %w", err)
	}
	client := &acme.Client{Key: key, DirectoryURL: n.DirectoryURL, HTTPClient: n.HTTPClient}
	if _, err := client.Register(ctx, &acme.Account{}, acme.AcceptTOS); err != nil && !errors.Is(err, acme.ErrAccountAlreadyExists) {
		return nil, caReason(err), fmt.Errorf("registering the ACME account: %w", err)
	}
	n.client = client
	return client, 0, nil
}

// accountKey reads the node's account key, and generates it at first use. The
// key stays in its file and is sent nowhere.
func accountKey(path string) (*ecdsa.PrivateKey, error) {
	existing, err := os.ReadFile(path)
	if err == nil {
		block, _ := pem.Decode(existing)
		if block == nil {
			return nil, fmt.Errorf("%s is not PEM", path)
		}
		return x509.ParseECPrivateKey(block.Bytes)
	}
	if !errors.Is(err, os.ErrNotExist) {
		return nil, err
	}
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, err
	}
	der, err := x509.MarshalECPrivateKey(key)
	if err != nil {
		return nil, err
	}
	tmp := fmt.Sprintf("%s.tmp.%d", path, time.Now().UnixNano())
	if err := os.WriteFile(tmp, pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: der}), 0o600); err != nil {
		return nil, err
	}
	if err := os.Rename(tmp, path); err != nil {
		return nil, err
	}
	return key, nil
}
