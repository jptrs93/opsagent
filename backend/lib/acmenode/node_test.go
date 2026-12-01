package acmenode

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/acmenode/acmetest"
)

const (
	requested       = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED
	challengePosted = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED
	challengeReady  = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY
	issued          = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED
	failed          = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
)

// cluster stands in for the primary and for the proxy of each node. It
// applies the reports of a node as the primary does, and sends every node
// the attempts after each write.
type cluster struct {
	t  *testing.T
	ca *acmetest.Server

	mu       sync.Mutex
	attempts map[uint64]*apigen.AcmeIssuanceAttempt
	certs    map[uint64][]byte
	reasons  map[uint64]string
	holders  map[uint64]*Holder
	nodes    map[uint64]*Node
	served   map[uint64][]apigen.AcmeHttpChallenge
	held     map[uint64]bool
	asked    []acmetest.Challenge
}

type report struct {
	c      *cluster
	nodeID uint64
}

func newCluster(t *testing.T, nodeIDs ...uint64) *cluster {
	t.Helper()
	c := &cluster{
		t: t, ca: acmetest.New(),
		attempts: make(map[uint64]*apigen.AcmeIssuanceAttempt), certs: make(map[uint64][]byte), reasons: make(map[uint64]string),
		holders: make(map[uint64]*Holder), nodes: make(map[uint64]*Node), served: make(map[uint64][]apigen.AcmeHttpChallenge), held: make(map[uint64]bool),
	}
	t.Cleanup(c.ca.Close)
	c.ca.Validate = c.validate
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	dir := t.TempDir()
	for _, id := range nodeIDs {
		holder := NewHolder()
		node := &Node{NodeID: id, Holder: holder, Primary: report{c, id}, DirectoryURL: c.ca.DirectoryURL(), AccountKeyPath: filepath.Join(dir, fmt.Sprintf("node%d.key", id))}
		c.holders[id], c.nodes[id] = holder, node
	}
	for _, id := range nodeIDs {
		go c.nodes[id].Run(ctx)
		go c.proxy(ctx, id)
	}
	return c
}

// proxy writes the answers of a node's attempts as the net state writer does,
// and tells the node which attempts it serves. A held node writes nothing.
func (c *cluster) proxy(ctx context.Context, nodeID uint64) {
	updates, unsubscribe := c.holders[nodeID].Subscribe()
	defer unsubscribe()
	ticker := time.NewTicker(5 * time.Millisecond)
	defer ticker.Stop()
	for {
		c.mu.Lock()
		held := c.held[nodeID]
		c.mu.Unlock()
		if !held {
			attempts := c.holders[nodeID].Get().Attempts
			c.mu.Lock()
			c.served[nodeID] = Answers(attempts)
			c.mu.Unlock()
			c.nodes[nodeID].Served(Answered(attempts))
		}
		select {
		case <-ctx.Done():
			return
		case <-updates:
		case <-ticker.C:
		}
	}
}

func (c *cluster) validate(asked acmetest.Challenge) error {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.asked = append(c.asked, asked)
	for _, a := range c.attempts {
		if a.Hostname != asked.Hostname || !a.State.Open() {
			continue
		}
		for _, nodeID := range a.AnsweringNodes {
			serves := slices.ContainsFunc(c.served[nodeID], func(answer apigen.AcmeHttpChallenge) bool {
				return answer.Hostname == asked.Hostname && answer.Token == asked.Token && answer.KeyAuthorization == asked.KeyAuthorization && challengeType(answer.Method) == asked.Type
			})
			if !serves {
				return fmt.Errorf("node %d does not serve the answer", nodeID)
			}
		}
		return nil
	}
	return errors.New("no open attempt for the hostname")
}

func (c *cluster) publishLocked() {
	var attempts []apigen.AcmeIssuanceAttempt
	for _, id := range slices.Sorted(func(yield func(uint64) bool) {
		for id := range c.attempts {
			if !yield(id) {
				return
			}
		}
	}) {
		attempts = append(attempts, *c.attempts[id])
	}
	for _, holder := range c.holders {
		holder.Set(slices.Clone(attempts), true)
	}
}

func (c *cluster) put(attempt apigen.AcmeIssuanceAttempt) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.attempts[attempt.ID] = &attempt
	c.publishLocked()
}

func (c *cluster) get(id uint64) apigen.AcmeIssuanceAttempt {
	c.mu.Lock()
	defer c.mu.Unlock()
	return *c.attempts[id]
}

func (c *cluster) hold(nodeID uint64, held bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.held[nodeID] = held
}

func (c *cluster) waitFor(id uint64, want apigen.AcmeIssuanceState) apigen.AcmeIssuanceAttempt {
	c.t.Helper()
	deadline := time.Now().Add(10 * time.Second)
	for {
		got := c.get(id)
		if got.State == want {
			return got
		}
		if time.Now().After(deadline) {
			c.mu.Lock()
			reason := c.reasons[id]
			c.mu.Unlock()
			c.t.Fatalf("attempt %d is %v (%s), want %v", id, got.State, reason, want)
		}
		time.Sleep(5 * time.Millisecond)
	}
}

func (r report) apply(attemptID uint64, fn func(*apigen.AcmeIssuanceAttempt) error) error {
	r.c.mu.Lock()
	defer r.c.mu.Unlock()
	a := r.c.attempts[attemptID]
	if a == nil {
		return errors.New("no such attempt")
	}
	if !a.State.Open() {
		return errors.New("the attempt is closed")
	}
	if err := fn(a); err != nil {
		return err
	}
	r.c.publishLocked()
	return nil
}

func (r report) ReportChallenge(_ context.Context, attemptID uint64, token, keyAuthorization string) error {
	return r.apply(attemptID, func(a *apigen.AcmeIssuanceAttempt) error {
		if a.Initiator != r.nodeID || a.State != requested {
			return errors.New("not the initiator of a requested attempt")
		}
		a.State = challengePosted
		a.Challenge = apigen.Some(apigen.AcmeChallengeAnswer{Token: token, KeyAuthorization: keyAuthorization})
		return nil
	})
}

func (r report) ReportReady(_ context.Context, attemptID uint64) error {
	return r.apply(attemptID, func(a *apigen.AcmeIssuanceAttempt) error {
		if a.State != challengePosted || !slices.Contains(a.AnsweringNodes, r.nodeID) {
			return errors.New("not an answering node of a posted attempt")
		}
		if !reported(a, r.nodeID) {
			a.ReadyReports = append(a.ReadyReports, apigen.AcmeChallengeReadyReport{Node: r.nodeID, Time: time.Now()})
		}
		if len(a.ReadyReports) == len(a.AnsweringNodes) {
			a.State = challengeReady
		}
		return nil
	})
}

func (r report) RegisterCertificate(_ context.Context, attemptID uint64, chainPEM, keyPEM []byte) error {
	return r.apply(attemptID, func(a *apigen.AcmeIssuanceAttempt) error {
		if a.Initiator != r.nodeID || a.State == challengePosted {
			return errors.New("not the initiator of an attempt that takes a certificate")
		}
		a.State = issued
		r.c.certs[attemptID] = slices.Concat(chainPEM, keyPEM)
		return nil
	})
}

func (r report) ReportFailure(_ context.Context, attemptID uint64, reason string) error {
	return r.apply(attemptID, func(a *apigen.AcmeIssuanceAttempt) error {
		if a.Initiator != r.nodeID {
			return errors.New("not the initiator")
		}
		a.State = failed
		r.c.reasons[attemptID] = reason
		return nil
	})
}

func (c *cluster) wantCertificate(id uint64, hostname string) {
	c.t.Helper()
	c.mu.Lock()
	value := c.certs[id]
	c.mu.Unlock()
	pair, err := tls.X509KeyPair(value, value)
	if err != nil {
		c.t.Fatalf("the registered certificate and key do not pair: %v", err)
	}
	leaf, err := x509.ParseCertificate(pair.Certificate[0])
	if err != nil || leaf.VerifyHostname(hostname) != nil {
		c.t.Fatalf("the registered certificate is not for %s: %v", hostname, err)
	}
	if len(pair.Certificate) < 2 {
		c.t.Fatal("the registered chain has no issuer certificate")
	}
}

func TestNodeObtainsACertificateByEachMethod(t *testing.T) {
	for name, method := range map[string]apigen.AcmeChallenge{"http-01": apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, "tls-alpn-01": apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01} {
		t.Run(name, func(t *testing.T) {
			c := newCluster(t, 1)
			c.put(apigen.AcmeIssuanceAttempt{ID: 7, Hostname: "app.example.test", Attempt: 1, Method: method, Initiator: 1, AnsweringNodes: []uint64{1}, State: requested})
			got := c.waitFor(7, issued)
			c.wantCertificate(7, "app.example.test")
			if !got.Challenge.Present || len(got.ReadyReports) != 1 {
				t.Fatalf("issued attempt = %+v, want a posted challenge and the report of its one answering node", got)
			}
			c.mu.Lock()
			asked := slices.Clone(c.asked)
			c.mu.Unlock()
			if len(asked) != 1 || asked[0].Type != name || asked[0].KeyAuthorization != got.Challenge.Value.KeyAuthorization {
				t.Fatalf("the CA was asked %+v, want one %s validation of the posted key authorisation", asked, name)
			}
			info, err := os.Stat(c.nodes[1].AccountKeyPath)
			if err != nil || info.Mode().Perm() != 0o600 {
				t.Fatalf("account key file: %v mode=%v, want mode 0600", err, info.Mode().Perm())
			}
			if strings.Contains(got.Challenge.Value.KeyAuthorization, "PRIVATE") {
				t.Fatal("the key authorisation carries key material")
			}
		})
	}
}

func TestInitiatorValidatesOnlyOnceEveryAnsweringNodeServes(t *testing.T) {
	c := newCluster(t, 1, 2)
	c.hold(2, true)
	c.put(apigen.AcmeIssuanceAttempt{ID: 3, Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1, 2}, State: requested})
	c.waitFor(3, challengePosted)
	deadline := time.Now().Add(200 * time.Millisecond)
	for time.Now().Before(deadline) {
		if got := c.get(3); got.State != challengePosted || len(got.ReadyReports) > 1 {
			t.Fatalf("attempt = %+v, want it to wait in ChallengePosted for node 2", got)
		}
		time.Sleep(10 * time.Millisecond)
	}
	c.mu.Lock()
	asked := len(c.asked)
	c.mu.Unlock()
	if asked != 0 {
		t.Fatal("the CA was asked to validate before every answering node served the answer")
	}
	c.hold(2, false)
	got := c.waitFor(3, issued)
	if len(got.ReadyReports) != 2 {
		t.Fatalf("ready reports = %+v, want one from each answering node", got.ReadyReports)
	}
	c.wantCertificate(3, "app.example.test")
	if c.ca.Accounts() != 1 {
		t.Fatalf("%d ACME accounts were registered, want the initiator's alone", c.ca.Accounts())
	}
}

func TestRequestedGoesStraightToIssuedWhenTheCAHoldsAValidAuthorisation(t *testing.T) {
	c := newCluster(t, 1)
	c.ca.PreAuthorized = true
	c.put(apigen.AcmeIssuanceAttempt{ID: 4, Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1}, State: requested})
	got := c.waitFor(4, issued)
	if got.Challenge.Present {
		t.Fatalf("attempt = %+v, want no challenge posted", got)
	}
	c.wantCertificate(4, "app.example.test")
}

func TestInitiatorReportsAFailedValidation(t *testing.T) {
	c := newCluster(t, 1)
	c.ca.Validate = func(acmetest.Challenge) error { return errors.New("no answer") }
	c.put(apigen.AcmeIssuanceAttempt{ID: 5, Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1}, State: requested})
	c.waitFor(5, failed)
	c.mu.Lock()
	reason := c.reasons[5]
	c.mu.Unlock()
	if !strings.Contains(reason, "validation") {
		t.Fatalf("failure reason = %q, want the validation named", reason)
	}
}

func TestInitiatorWithNoOrderForAnOpenAttemptReportsItFailed(t *testing.T) {
	c := newCluster(t, 1)
	c.put(apigen.AcmeIssuanceAttempt{ID: 6, Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1}, State: challengePosted,
		Challenge: apigen.Some(apigen.AcmeChallengeAnswer{Token: "t", KeyAuthorization: "t.k"})})
	c.waitFor(6, failed)
	if c.ca.Orders() != 0 {
		t.Fatal("a node opened an order for an attempt that was already past Requested")
	}
}

func TestNodeRunsNoOrderForAttemptsNoSessionDelivered(t *testing.T) {
	c := newCluster(t, 1)
	attempt := apigen.AcmeIssuanceAttempt{ID: 8, Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1}, State: requested}
	c.mu.Lock()
	c.attempts[8] = &attempt
	c.mu.Unlock()
	c.holders[1].Set([]apigen.AcmeIssuanceAttempt{attempt}, false)
	time.Sleep(200 * time.Millisecond)
	if c.ca.Orders() != 0 || c.get(8).State != requested {
		t.Fatalf("orders=%d attempt=%+v, want nothing done for a stored projection", c.ca.Orders(), c.get(8))
	}
	c.put(attempt)
	c.waitFor(8, issued)
}

func TestBindingsNameTheLastIssuedAttemptOfAHostname(t *testing.T) {
	cert := func(id uint64) apigen.Maybe[apigen.AcmeIssuedCertificate] {
		return apigen.Some(apigen.AcmeIssuedCertificate{Secret: apigen.SecretRef{SecretID: 9, Version: uint32(id)}})
	}
	attempts := []apigen.AcmeIssuanceAttempt{
		{ID: 1, Hostname: "a.test", State: issued, Certificate: cert(1)},
		{ID: 2, Hostname: "a.test", State: issued, Certificate: cert(2)},
		{ID: 3, Hostname: "a.test", State: challengePosted, Method: apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01, Challenge: apigen.Some(apigen.AcmeChallengeAnswer{Token: "t", KeyAuthorization: "t.k"})},
		{ID: 4, Hostname: "b.test", State: failed},
		{ID: 5, Hostname: "c.test", State: requested},
	}
	bindings := Bindings(attempts)
	if len(bindings) != 1 || bindings["a.test"].Version != 2 {
		t.Fatalf("bindings = %+v, want a.test bound to its last issued attempt, whatever the state of a later one", bindings)
	}
	answers := Answers(attempts)
	if len(answers) != 1 || answers[0].Hostname != "a.test" || answers[0].Method != apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01 {
		t.Fatalf("answers = %+v, want the one posted challenge with its method", answers)
	}
	if got := Answered(attempts); len(got) != 1 || got[0] != 3 {
		t.Fatalf("answered = %v, want attempt 3", got)
	}
}
