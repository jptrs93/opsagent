package core

import (
	"bytes"
	"context"
	"crypto/tls"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"path/filepath"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/enrollment"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

const testInviteToken = "n_7.c2VjcmV0"

func testFacts(context.Context) (apigen.NodeFacts, error) {
	return apigen.NodeFacts{UnderlayAddress: apigen.Some(apigen.AddrOf(netip.MustParseAddr("192.0.2.2"))), WgPublicKey: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=",
		Architecture: apigen.Some(apigen.CpuArchitecture_CPU_ARCHITECTURE_AMD64), Capacity: apigen.Some(apigen.NodeCapacity{CpuCount: 2, MemoryBytes: 4 << 30, DiskBytes: 50 << 30}),
		Agent: apigen.Some(apigen.RunningRelease{Version: "v0.0.700", Sha256: make([]byte, 32)})}, nil
}

func TestEnrollmentPollDelay(t *testing.T) {
	for _, tc := range []struct {
		elapsed time.Duration
		want    time.Duration
	}{
		{0, 2 * time.Second},
		{59 * time.Second, 2 * time.Second},
		{time.Minute, 15 * time.Second},
		{119 * time.Second, 15 * time.Second},
		{2 * time.Minute, 30 * time.Second},
		{24 * time.Hour, 30 * time.Second},
	} {
		if got := enrollmentPollDelay(tc.elapsed); got != tc.want {
			t.Fatalf("enrollmentPollDelay(%s) = %s, want %s", tc.elapsed, got, tc.want)
		}
	}
}

func TestEnrollRefusesWhatIsNoInviteLink(t *testing.T) {
	dataDir := t.TempDir()
	err := Enroll(context.Background(), EnrollmentConfig{Invite: "primary:9444", DataDir: dataDir, ClusterKeyPath: filepath.Join(dataDir, "tls", "node.key")})
	if err == nil || errors.Is(err, ErrEnrollmentClosed) {
		t.Fatalf("Enroll error = %v, want an error of the link", err)
	}
	if _, statErr := os.Stat(filepath.Join(dataDir, "tls", "node.key")); !os.IsNotExist(statErr) {
		t.Fatal("a machine with no invite link made a key")
	}
}

func TestEnrollReturnsWhenContextCanceled(t *testing.T) {
	dataDir := t.TempDir()
	ctx, cancel := context.WithCancel(context.Background())
	cancel()

	start := time.Now()
	err := Enroll(ctx, EnrollmentConfig{
		Invite:         enrollment.FormatInviteLink("https://127.0.0.1:1", testInviteToken, certu.FormatSHA256Fingerprint(make([]byte, 32))),
		DataDir:        dataDir,
		ClusterKeyPath: filepath.Join(dataDir, "tls", "node.key"),
		Facts:          testFacts,
	})
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("Enroll error = %v, want context.Canceled", err)
	}
	if elapsed := time.Since(start); elapsed > 500*time.Millisecond {
		t.Fatalf("Enroll took %s after context cancellation", elapsed)
	}
}

// fakePrimary is the web listener of a primary as a machine that enrols
// reaches it. The machine does not authenticate it.
type fakePrimary struct {
	t             *testing.T
	caCert, caKey []byte
	web           *httptest.Server

	mu          sync.Mutex
	certificate func(req *apigen.NodeCertificateRequest) (*apigen.NodeCertificateReply, *apigen.ApiErr)
	request     func(req *apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr)
	requests    []*apigen.NodeEnrollmentRequest
	questions   int
}

func newFakePrimary(t *testing.T) *fakePrimary {
	t.Helper()
	caCert, caKey, err := certu.GenerateClusterCA("test-ca")
	if err != nil {
		t.Fatal(err)
	}
	p := &fakePrimary{t: t, caCert: caCert, caKey: caKey}
	answer := func(w http.ResponseWriter, body []byte, apiErr *apigen.ApiErr) {
		if apiErr != nil {
			w.WriteHeader(int(apiErr.Code))
			body = apiErr.Encode()
		}
		_, _ = w.Write(body)
	}
	web := http.NewServeMux()
	web.HandleFunc("POST /v1/nodes/enrollments/certificate", func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		req, err := apigen.DecodeNodeCertificateRequest(body)
		if err != nil {
			t.Errorf("certificate request did not decode: %v", err)
		}
		p.mu.Lock()
		p.questions++
		handler := p.certificate
		p.mu.Unlock()
		reply, apiErr := handler(req)
		if apiErr != nil {
			answer(w, nil, apiErr)
			return
		}
		answer(w, reply.Encode(), nil)
	})
	web.HandleFunc("POST /v1/nodes/enrollments/request", func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		req, err := apigen.DecodeNodeEnrollmentRequest(body)
		if err != nil {
			t.Errorf("enrollment request did not decode: %v", err)
		}
		p.mu.Lock()
		p.requests = append(p.requests, req)
		handler := p.request
		p.mu.Unlock()
		reply, apiErr := handler(req)
		if apiErr != nil {
			answer(w, nil, apiErr)
			return
		}
		answer(w, reply.Encode(), nil)
	})
	p.web = httptest.NewTLSServer(web)
	t.Cleanup(p.web.Close)

	return p
}

func (p *fakePrimary) link() string {
	fingerprint, err := certu.CertificatePEMSPKISHA256(p.caCert)
	if err != nil {
		p.t.Fatal(err)
	}
	return enrollment.FormatInviteLink(p.web.URL, testInviteToken, fingerprint)
}

// accepted is the answer of a primary whose user accepted the node of the
// certificate request.
func (p *fakePrimary) accepted(nodeID uint64, name string) func(*apigen.NodeCertificateRequest) (*apigen.NodeCertificateReply, *apigen.ApiErr) {
	return func(req *apigen.NodeCertificateRequest) (*apigen.NodeCertificateReply, *apigen.ApiErr) {
		identifier, err := certu.SecondaryCertificateRequestIdentifier(req.CertificateRequest)
		if err != nil {
			p.t.Errorf("certificate request: %v", err)
		}
		_, cert, err := certu.SignSecondaryCertificateRequestFromPEM(p.caCert, p.caKey, req.CertificateRequest, identifier)
		if err != nil {
			p.t.Errorf("signing: %v", err)
		}
		return &apigen.NodeCertificateReply{
			State:    apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_ACCEPTED,
			Enrolled: apigen.Some(apigen.NodeEnrolled{NodeID: nodeID, NodeName: name, CaCertificate: p.caCert, NodeCertificate: cert}),
		}, nil
	}
}

func certificateState(state apigen.NodeEnrollmentState) func(*apigen.NodeCertificateRequest) (*apigen.NodeCertificateReply, *apigen.ApiErr) {
	return func(*apigen.NodeCertificateRequest) (*apigen.NodeCertificateReply, *apigen.ApiErr) {
		return &apigen.NodeCertificateReply{State: state}, nil
	}
}

func (p *fakePrimary) step(t *testing.T) (*apigen.NodeEnrolled, error) {
	t.Helper()
	link, err := enrollment.ParseInviteLink(p.link())
	if err != nil {
		t.Fatal(err)
	}
	keyPEM, err := certu.GenerateSecondaryKey()
	if err != nil {
		t.Fatal(err)
	}
	machineID, csrPEM, err := certu.SecondaryIdentity(keyPEM)
	if err != nil {
		t.Fatal(err)
	}
	capi := apigen.NewApiServerCapi(link.BaseURL, apigen.WithApiServerCapiHTTPClient(enrollmentHTTPClient()))
	return enrollmentStep(context.Background(), capi, link, "v0.0.700", csrPEM, func() (apigen.Node, error) {
		return apigen.Node{
			Status:   apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED,
			Operator: apigen.NodeOperator{Name: machineID, Roles: []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_SECONDARY}},
			Reported: apigen.NodeReported{Identifier: machineID, UnderlayAddress: apigen.AddrOf(netip.MustParseAddr("192.0.2.2")), WgPublicKey: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="},
			Invite:   apigen.Some(link.InviteID),
		}, nil
	})
}

func TestEnrollmentStepAsksForTheCertificateBeforeItRequests(t *testing.T) {
	p := newFakePrimary(t)
	p.request = func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr) {
		t.Error("a machine the primary knows made a request for enrolment")
		return &apigen.WriteReply{}, nil
	}

	p.certificate = certificateState(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_PENDING)
	if enrolled, err := p.step(t); enrolled != nil || err != nil {
		t.Fatalf("a pending node: %+v, %v, want to wait", enrolled, err)
	}

	p.certificate = certificateState(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_REJECTED)
	if enrolled, err := p.step(t); enrolled != nil || !errors.Is(err, ErrEnrollmentClosed) {
		t.Fatalf("a rejected node: %+v, %v, want a closed enrolment", enrolled, err)
	}

	p.certificate = p.accepted(4, "worker")
	enrolled, err := p.step(t)
	if err != nil || enrolled == nil || enrolled.NodeID != 4 || enrolled.NodeName != "worker" || len(enrolled.NodeCertificate) == 0 {
		t.Fatalf("an accepted node: %+v, %v", enrolled, err)
	}

	p.certificate = certificateState(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_ACCEPTED)
	if enrolled, err := p.step(t); enrolled != nil || err == nil || errors.Is(err, ErrEnrollmentClosed) {
		t.Fatalf("an accepted node with no certificate: %+v, %v, want an error that a retry can clear", enrolled, err)
	}

	p.certificate = func(*apigen.NodeCertificateRequest) (*apigen.NodeCertificateReply, *apigen.ApiErr) {
		return nil, &apigen.ApiErr{Code: http.StatusServiceUnavailable, DisplayErr: "Cluster CA is not configured"}
	}
	if enrolled, err := p.step(t); enrolled != nil || err == nil || errors.Is(err, ErrEnrollmentClosed) {
		t.Fatalf("a primary that cannot answer: %+v, %v, want an error that a retry can clear", enrolled, err)
	}
	if p.questions != 5 {
		t.Fatalf("the machine asked %d times, want 5", p.questions)
	}
}

func TestEnrollmentStepRequestsWhenThePrimaryDoesNotKnowTheMachine(t *testing.T) {
	p := newFakePrimary(t)
	p.certificate = certificateState(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_UNKNOWN)
	p.request = func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr) {
		return &apigen.WriteReply{Result: apigen.WriteReplyResultOneof{Receipt: &apigen.BlockFrame{Block: apigen.BlockMeta{BlockSeq: 9}}}}, nil
	}
	if enrolled, err := p.step(t); enrolled != nil || err != nil {
		t.Fatalf("a request that was written: %+v, %v, want to wait", enrolled, err)
	}
	if len(p.requests) != 1 {
		t.Fatalf("the machine made %d requests, want 1", len(p.requests))
	}
	req := p.requests[0]
	identifier, err := certu.SecondaryCertificateRequestIdentifier(req.CertificateRequest)
	if err != nil {
		t.Fatalf("the certificate request of the request: %v", err)
	}
	if req.Token != testInviteToken || req.ClusterProtocolVersion != apigen.ClusterProtocolVersion ||
		req.Write.OperationGroupID != apigen.OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST || len(req.Write.Mutations) != 1 {
		t.Fatalf("request = %+v", req)
	}
	m := req.Write.Mutations[0]
	node := m.Body.Payload.Value.Value.Node
	if m.Header.Kind != apigen.MutationKind_MUTATION_KIND_CREATE || m.Header.EntityType != apigen.CoreEntityType_CORE_ENTITY_NODE || m.Header.EntityID != 0 || m.Header.Version != 1 || node == nil {
		t.Fatalf("mutation = %+v", m)
	}
	if node.Reported.Identifier != identifier || node.Operator.Name != identifier || node.Invite.Value != 7 || node.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED {
		t.Fatalf("the node of the request = %+v, want the machine %s with the invite 7", node, identifier)
	}
}

func TestEnrollmentStepTellsAClosedInviteFromARefusalARetryCanClear(t *testing.T) {
	p := newFakePrimary(t)
	p.certificate = certificateState(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_UNKNOWN)
	refusal := func(value apigen.OperationRejectionValueOneof) func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr) {
		return func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr) {
			refused := &apigen.OperationError{}
			refused.Rejection.Value = value
			return &apigen.WriteReply{Result: apigen.WriteReplyResultOneof{Refused: refused}}, nil
		}
	}
	group := func(rule apigen.GroupRule) apigen.OperationRejectionValueOneof {
		return apigen.OperationRejectionValueOneof{Group: &apigen.GroupRejection{Group: apigen.OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST, Rule: rule}}
	}

	p.request = func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr) {
		return nil, &apigen.ApiErr{Code: http.StatusUnauthorized, DisplayErr: "Node invite is not valid"}
	}
	if _, err := p.step(t); !errors.Is(err, ErrEnrollmentClosed) {
		t.Fatalf("a token the primary does not take: %v, want a closed enrolment", err)
	}

	p.request = refusal(group(apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED))
	if _, err := p.step(t); !errors.Is(err, ErrEnrollmentClosed) {
		t.Fatalf("an invite that is closed: %v, want a closed enrolment", err)
	}

	for name, request := range map[string]func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr){
		"another rule of the group": refusal(group(apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_UNDERLAY_FAMILY)),
		"a law":                     refusal(apigen.OperationRejectionValueOneof{Laws: &apigen.LawViolations{Mutations: []apigen.MutationViolations{{Violations: []apigen.Violation{{Law: apigen.LawNodeNodeName.Identity()}}}}}}),
		"a rate limit": func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr) {
			return nil, &apigen.ApiErr{Code: http.StatusTooManyRequests, DisplayErr: "Too many requests"}
		},
		"another protocol": func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr) {
			return nil, &apigen.ApiErr{Code: http.StatusBadRequest, DisplayErr: "Cluster protocol mismatch"}
		},
	} {
		p.request = request
		if enrolled, err := p.step(t); enrolled != nil || err == nil || errors.Is(err, ErrEnrollmentClosed) {
			t.Fatalf("%s: %+v, %v, want an error that leaves the enrolment open", name, enrolled, err)
		}
	}
}

func enrolledFor(t *testing.T) (caCert, caKey, keyPEM []byte, machineID string, enrolled *apigen.NodeEnrolled, fingerprint []byte) {
	t.Helper()
	caCert, caKey, err := certu.GenerateClusterCA("test-ca")
	if err != nil {
		t.Fatal(err)
	}
	keyPEM, err = certu.GenerateSecondaryKey()
	if err != nil {
		t.Fatal(err)
	}
	machineID, csrPEM, err := certu.SecondaryIdentity(keyPEM)
	if err != nil {
		t.Fatal(err)
	}
	_, cert, err := certu.SignSecondaryCertificateRequestFromPEM(caCert, caKey, csrPEM, machineID)
	if err != nil {
		t.Fatal(err)
	}
	text, err := certu.CertificatePEMSPKISHA256(caCert)
	if err != nil {
		t.Fatal(err)
	}
	fingerprint, err = certu.ParseSHA256Fingerprint(text)
	if err != nil {
		t.Fatal(err)
	}
	return caCert, caKey, keyPEM, machineID, &apigen.NodeEnrolled{NodeID: 2, NodeName: "worker", CaCertificate: caCert, NodeCertificate: cert}, fingerprint
}

func TestCheckEnrolledAcceptsOnlyTheCAOfTheLinkAndACertificateOfThisMachine(t *testing.T) {
	caCert, caKey, keyPEM, machineID, enrolled, fingerprint := enrolledFor(t)
	if err := checkEnrolled(enrolled, fingerprint, machineID, keyPEM); err != nil {
		t.Fatalf("checkEnrolled of what the cluster CA signed for this machine: %v", err)
	}

	otherCA, otherCAKey, _, otherID, other, otherFingerprint := enrolledFor(t)
	peerKey, err := certu.GenerateSecondaryKey()
	if err != nil {
		t.Fatal(err)
	}
	peerID, peerCSR, err := certu.SecondaryIdentity(peerKey)
	if err != nil {
		t.Fatal(err)
	}
	_, peerCert, err := certu.SignSecondaryCertificateRequestFromPEM(caCert, caKey, peerCSR, peerID)
	if err != nil {
		t.Fatal(err)
	}
	forgedForMe, _, err := certu.GenerateNodeCertificate(otherCA, otherCAKey, machineID)
	if err != nil {
		t.Fatal(err)
	}
	sameNameOtherKey, _, err := certu.GenerateNodeCertificate(caCert, caKey, machineID)
	if err != nil {
		t.Fatal(err)
	}
	with := func(change func(e *apigen.NodeEnrolled)) *apigen.NodeEnrolled {
		e := *enrolled
		change(&e)
		return &e
	}
	for name, tc := range map[string]struct {
		enrolled    *apigen.NodeEnrolled
		fingerprint []byte
	}{
		"no node id":                {with(func(e *apigen.NodeEnrolled) { e.NodeID = 0 }), fingerprint},
		"the CA of another cluster": {with(func(e *apigen.NodeEnrolled) { e.CaCertificate = otherCA }), fingerprint},
		"a link of another cluster": {enrolled, otherFingerprint},
		"another CA with its own certificate for this machine": {with(func(e *apigen.NodeEnrolled) {
			e.CaCertificate, e.NodeCertificate = otherCA, forgedForMe
		}), fingerprint},
		"a certificate another CA signed":                   {with(func(e *apigen.NodeEnrolled) { e.NodeCertificate = forgedForMe }), fingerprint},
		"the certificate of another machine of the cluster": {with(func(e *apigen.NodeEnrolled) { e.NodeCertificate = peerCert }), fingerprint},
		"a certificate of this name for another key":        {with(func(e *apigen.NodeEnrolled) { e.NodeCertificate = sameNameOtherKey }), fingerprint},
		"no certificate": {with(func(e *apigen.NodeEnrolled) { e.NodeCertificate = nil }), fingerprint},
		"no CA":          {with(func(e *apigen.NodeEnrolled) { e.CaCertificate = nil }), fingerprint},
		"a CA that is no certificate": {with(func(e *apigen.NodeEnrolled) {
			e.CaCertificate = []byte("-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n")
		}), fingerprint},
	} {
		if err := checkEnrolled(tc.enrolled, tc.fingerprint, machineID, keyPEM); err == nil {
			t.Fatalf("%s: checkEnrolled accepted it", name)
		}
	}
	if err := checkEnrolled(other, otherFingerprint, otherID, keyPEM); err == nil {
		t.Fatal("checkEnrolled accepted the certificate of a machine whose key this machine does not hold")
	}
}

// An accepted machine stores the id of its node and then its certificate.
// It takes its first projection from its first session.
func TestEnrollOfAnAcceptedMachineStoresItsNodeIDAndItsCertificate(t *testing.T) {
	p := newFakePrimary(t)
	p.certificate = p.accepted(2, "worker")
	p.request = func(*apigen.NodeEnrollmentRequest) (*apigen.WriteReply, *apigen.ApiErr) {
		t.Error("an accepted machine made a request for enrolment")
		return &apigen.WriteReply{}, nil
	}
	dataDir := t.TempDir()
	caPath, certPath, keyPath := certu.SecondaryTLSPaths(filepath.Join(dataDir, "tls"))
	cfg := EnrollmentConfig{
		Invite: p.link(), DataDir: dataDir,
		ClusterCAPath: caPath, ClusterCertPath: certPath, ClusterKeyPath: keyPath,
		OpendeployVersion: "v0.0.700", Facts: testFacts,
	}
	if err := Enroll(context.Background(), cfg); err != nil {
		t.Fatalf("Enroll: %v", err)
	}

	keyPEM, err := os.ReadFile(keyPath)
	if err != nil {
		t.Fatal(err)
	}
	gotCA, err := os.ReadFile(caPath)
	if err != nil || !bytes.Equal(gotCA, p.caCert) {
		t.Fatalf("the stored cluster CA is not the CA of the primary: %v", err)
	}
	certPEM, err := os.ReadFile(certPath)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := tls.X509KeyPair(certPEM, keyPEM); err != nil {
		t.Fatalf("the stored certificate is not for the stored key: %v", err)
	}
	store := state.Open(filepath.Join(dataDir, DBName))
	defer store.Close()
	if id, ok := store.NodeID(); !ok || id != 2 {
		t.Fatalf("the stored node id is %d (stored=%v), want 2", id, ok)
	}
}

func TestEnrollStoresNothingWhenTheAnswerIsNotOfTheClusterOfTheLink(t *testing.T) {
	p := newFakePrimary(t)
	impostor := newFakePrimary(t)
	p.certificate = impostor.accepted(2, "worker")
	dataDir := t.TempDir()
	caPath, certPath, keyPath := certu.SecondaryTLSPaths(filepath.Join(dataDir, "tls"))
	err := Enroll(context.Background(), EnrollmentConfig{
		Invite: p.link(), DataDir: dataDir,
		ClusterCAPath: caPath, ClusterCertPath: certPath, ClusterKeyPath: keyPath, Facts: testFacts,
	})
	if err == nil || errors.Is(err, ErrEnrollmentClosed) {
		t.Fatalf("Enroll = %v, want the refusal of the certificate", err)
	}
	for _, path := range []string{caPath, certPath, filepath.Join(dataDir, DBName)} {
		if _, statErr := os.Stat(path); !os.IsNotExist(statErr) {
			t.Fatalf("the machine stored %s from an answer it did not accept", path)
		}
	}
}

func TestEnrollOfARejectedMachineIsClosed(t *testing.T) {
	p := newFakePrimary(t)
	p.certificate = certificateState(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_REJECTED)
	dataDir := t.TempDir()
	caPath, certPath, keyPath := certu.SecondaryTLSPaths(filepath.Join(dataDir, "tls"))
	err := Enroll(context.Background(), EnrollmentConfig{
		Invite: p.link(), DataDir: dataDir,
		ClusterCAPath: caPath, ClusterCertPath: certPath, ClusterKeyPath: keyPath, Facts: testFacts,
	})
	if !errors.Is(err, ErrEnrollmentClosed) {
		t.Fatalf("Enroll = %v, want a closed enrolment", err)
	}
	if _, statErr := os.Stat(certPath); !os.IsNotExist(statErr) {
		t.Fatal("a rejected machine stored a certificate")
	}
}

func TestLoadOrGenerateClusterKeyIsStable(t *testing.T) {
	path := filepath.Join(t.TempDir(), "tls", "node.key")
	first, err := loadOrGenerateClusterKey(path)
	if err != nil {
		t.Fatal(err)
	}
	info, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode().Perm() != 0o600 {
		t.Fatalf("cluster key mode = %v, want 0600", info.Mode().Perm())
	}
	second, err := loadOrGenerateClusterKey(path)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(first, second) {
		t.Fatal("cluster key changed between loads")
	}
	firstID, firstCSR, err := certu.SecondaryIdentity(first)
	if err != nil {
		t.Fatal(err)
	}
	secondID, _, err := certu.SecondaryIdentity(second)
	if err != nil {
		t.Fatal(err)
	}
	if firstID != secondID {
		t.Fatalf("identifiers differ across loads: %s vs %s", firstID, secondID)
	}
	if err := certu.VerifySecondaryCertificateRequest(firstCSR, firstID); err != nil {
		t.Fatal(err)
	}
	if _, err := loadOrGenerateClusterKey(""); err == nil {
		t.Fatal("empty cluster key path was accepted")
	}
}
