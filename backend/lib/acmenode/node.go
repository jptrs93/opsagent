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
	"os"
	"slices"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"golang.org/x/crypto/acme"
)

const (
	AccountKeyFileName = "acme_account.key"
	DirectoryEnv       = "OPENDEPLOY_ACME_DIRECTORY"

	reportTimeout  = 15 * time.Second
	reportInterval = 10 * time.Second
)

// Primary is what a node reports to on an attempt.
type Primary interface {
	ReportChallenge(ctx context.Context, attemptID uint64, token, keyAuthorization string) error
	ReportReady(ctx context.Context, attemptID uint64) error
	RegisterCertificate(ctx context.Context, attemptID uint64, chainPEM, keyPEM []byte) error
	ReportFailure(ctx context.Context, attemptID uint64, reason string) error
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
			go n.fail(ctx, a.ID, errors.New("the initiator holds no order for this attempt"))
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
	if err := n.Primary.ReportReady(reportCtx, attemptID); err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("reporting that the answer of ACME attempt %d is served failed", attemptID), "err", err)
	}
}

func (n *Node) fail(ctx context.Context, attemptID uint64, cause error) {
	slog.WarnContext(ctx, fmt.Sprintf("ACME attempt %d failed", attemptID), "err", cause)
	reportCtx, cancel := context.WithTimeout(ctx, reportTimeout)
	defer cancel()
	if err := n.Primary.ReportFailure(reportCtx, attemptID, cause.Error()); err != nil {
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
	chain, key, err := n.order(ctx, r, attempt)
	if err == nil {
		err = n.Primary.RegisterCertificate(ctx, attempt.ID, chain, key)
	}
	if err == nil {
		slog.InfoContext(ctx, fmt.Sprintf("ACME certificate registered for %s attempt=%d", attempt.Hostname, attempt.ID))
		return
	}
	if ctx.Err() != nil {
		return
	}
	n.fail(ctx, attempt.ID, err)
}

func (n *Node) order(ctx context.Context, r *run, attempt apigen.AcmeIssuanceAttempt) ([]byte, []byte, error) {
	client, err := n.acmeClient(ctx)
	if err != nil {
		return nil, nil, err
	}
	order, err := client.AuthorizeOrder(ctx, acme.DomainIDs(attempt.Hostname))
	if err != nil {
		return nil, nil, fmt.Errorf("opening the order: %w", err)
	}
	want := challengeType(attempt.Method)
	for _, authzURL := range order.AuthzURLs {
		authz, err := client.GetAuthorization(ctx, authzURL)
		if err != nil {
			return nil, nil, fmt.Errorf("reading the authorisation: %w", err)
		}
		if authz.Status == acme.StatusValid {
			continue
		}
		index := slices.IndexFunc(authz.Challenges, func(c *acme.Challenge) bool { return c.Type == want })
		if index < 0 {
			return nil, nil, fmt.Errorf("the CA offers no %s challenge", want)
		}
		challenge := authz.Challenges[index]
		keyAuthorization, err := client.HTTP01ChallengeResponse(challenge.Token)
		if err != nil {
			return nil, nil, err
		}
		if err := n.Primary.ReportChallenge(ctx, attempt.ID, challenge.Token, keyAuthorization); err != nil {
			return nil, nil, fmt.Errorf("reporting the challenge: %w", err)
		}
		select {
		case <-r.ready:
		case <-ctx.Done():
			return nil, nil, ctx.Err()
		}
		if _, err := client.Accept(ctx, challenge); err != nil {
			return nil, nil, fmt.Errorf("asking the CA to validate: %w", err)
		}
		if _, err := client.WaitAuthorization(ctx, authzURL); err != nil {
			return nil, nil, fmt.Errorf("validation: %w", err)
		}
	}
	certKey, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, nil, err
	}
	csr, err := x509.CreateCertificateRequest(rand.Reader, &x509.CertificateRequest{DNSNames: []string{attempt.Hostname}}, certKey)
	if err != nil {
		return nil, nil, err
	}
	chain, _, err := client.CreateOrderCert(ctx, order.FinalizeURL, csr, true)
	if err != nil {
		return nil, nil, fmt.Errorf("finalising the order: %w", err)
	}
	keyDER, err := x509.MarshalECPrivateKey(certKey)
	if err != nil {
		return nil, nil, err
	}
	var chainPEM []byte
	for _, der := range chain {
		chainPEM = append(chainPEM, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der})...)
	}
	return chainPEM, pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: keyDER}), nil
}

func (n *Node) acmeClient(ctx context.Context) (*acme.Client, error) {
	n.mu.Lock()
	defer n.mu.Unlock()
	if n.client != nil {
		return n.client, nil
	}
	key, err := accountKey(n.AccountKeyPath)
	if err != nil {
		return nil, fmt.Errorf("the ACME account key: %w", err)
	}
	client := &acme.Client{Key: key, DirectoryURL: n.DirectoryURL, HTTPClient: n.HTTPClient}
	if _, err := client.Register(ctx, &acme.Account{}, acme.AcceptTOS); err != nil && !errors.Is(err, acme.ErrAccountAlreadyExists) {
		return nil, fmt.Errorf("registering the ACME account: %w", err)
	}
	n.client = client
	return client, nil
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
