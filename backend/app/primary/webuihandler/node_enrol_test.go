package webuihandler

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/pem"
	"errors"
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/lib/enrollment"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

func newEnrolTestHandler(t *testing.T) *Handler {
	t.Helper()
	h, _ := newEnforcementTestHandler(t)
	if _, err := pki.BootstrapPrimary(h.Secrets, "primary", certu.PrimaryServerName); err != nil {
		t.Fatalf("pki.BootstrapPrimary: %v", err)
	}
	return h
}

// enrolMachine is a machine that asks to be enrolled: its key, and the
// identifier and the certificate request the key gives.
type enrolMachine struct {
	keyPEM     []byte
	identifier string
	csr        []byte
	underlay   string
}

func newEnrolMachine(t *testing.T, underlay string) enrolMachine {
	t.Helper()
	keyPEM, err := certu.GenerateSecondaryKey()
	if err != nil {
		t.Fatal(err)
	}
	identifier, csr, err := certu.SecondaryIdentity(keyPEM)
	if err != nil {
		t.Fatal(err)
	}
	return enrolMachine{keyPEM: keyPEM, identifier: identifier, csr: csr, underlay: underlay}
}

func (m enrolMachine) request(token string, invite uint64) *apigen.NodeEnrollmentRequest {
	node := statetest.EnrollmentNode(invite, apigen.NodeReported{Identifier: m.identifier, UnderlayAddress: mustAddr(m.underlay)})
	return &apigen.NodeEnrollmentRequest{
		Token:                  token,
		Write:                  apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST, Mutations: []apigen.Mutation{apigen.NodeEnrollmentMutationOf(node)}},
		CertificateRequest:     m.csr,
		ClusterProtocolVersion: apigen.ClusterProtocolVersion,
	}
}

func (m enrolMachine) certificate(t *testing.T, h *Handler) *apigen.NodeCertificateReply {
	t.Helper()
	reply, err := h.PostV1NodesEnrollmentsCertificate(machineCtx(), &apigen.NodeCertificateRequest{CertificateRequest: m.csr, ClusterProtocolVersion: apigen.ClusterProtocolVersion})
	if err != nil {
		t.Fatalf("PostV1NodesEnrollmentsCertificate: %v", err)
	}
	return reply
}

// machineCtx is the context of a request that carries no session.
func machineCtx() apigen.Context { return apigen.Context{Ctx: context.Background()} }

func createNodeInvite(t *testing.T, h *Handler, invite apigen.NodeInvite) *nodeInviteCreated {
	t.Helper()
	created, err := h.postNodeInvite(enforceCtx(1, false), invite)
	if err != nil {
		t.Fatalf("the create of a node invite: %v", err)
	}
	return created
}

// requested makes the request of the machine and returns the id of its
// node and the block of the request.
func (m enrolMachine) requested(t *testing.T, h *Handler, invite *nodeInviteCreated) (uint64, int64) {
	t.Helper()
	reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), m.request(invite.Token, invite.ID))
	if err != nil || reply.Result.Receipt == nil {
		t.Fatalf("PostV1NodesEnrollmentsRequest = %+v, %v, want a receipt", reply, err)
	}
	row, err := h.Store.Queries().GetNodeRowByIdentifier(context.Background(), m.identifier)
	if err != nil {
		t.Fatal(err)
	}
	return row.Event.NodeID, row.Event.Meta.BlockSeq()
}

func TestANodeInviteIsCreatedThroughTheWriteWithTheHashOfATokenItsAuthorMade(t *testing.T) {
	h := newEnrolTestHandler(t)
	for _, userID := range []uint64{2, 3} {
		if _, err := h.postNodeInvite(enforceCtx(userID, false), apigen.NodeInvite{}); !errors.Is(err, state.ErrDenied) {
			t.Fatalf("user %d created a node invite: %v, want a refusal of access", userID, err)
		}
		if _, err := h.GetV1NodeInvitesClusterCa(enforceCtx(userID, false)); !errors.Is(err, AccessDeniedErr) {
			t.Fatalf("user %d read the fingerprint of the cluster CA: %v, want AccessDeniedErr", userID, err)
		}
	}
	create := func(invite apigen.NodeInvite) error {
		m := apigen.CreateMutationOf(nodeInviteEntityT, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NodeInvite: &invite}})
		m.Header.Version = 1
		_, err := h.postWrite(enforceCtx(1, false), &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{m}})
		return err
	}
	key, limit := testLinkKey(), apigen.Some(uint32(3))
	for name, invite := range map[string]apigen.NodeInvite{
		"no key":               {MaxUses: limit},
		"a short key":          {LinkKey: "short", MaxUses: limit},
		"a key with a dot":     {LinkKey: key + ".more", MaxUses: limit},
		"no limit":             {LinkKey: key},
		"a limit of no node":   {LinkKey: key, MaxUses: apigen.Some(uint32(0))},
		"a limit above 1000":   {LinkKey: key, MaxUses: apigen.Some(uint32(1001))},
		"a use":                {LinkKey: key, MaxUses: limit, Uses: 1},
		"a revocation":         {LinkKey: key, MaxUses: limit, RevokedAt: revokedNow()},
		"space around a label": {LinkKey: key, MaxUses: limit, Label: " rack 4"},
	} {
		if err := create(invite); !errors.Is(err, laws.ErrNodeInviteForm) {
			t.Fatalf("%s: %v, want ErrNodeInviteForm", name, err)
		}
	}
	if rows, err := h.Store.Queries().ListNodeInvites(context.Background()); err != nil || len(rows) != 0 {
		t.Fatalf("a refused create wrote an invite: %+v, %v", rows, err)
	}

	expiry := time.Now().Add(48 * time.Hour).Truncate(time.Millisecond)
	created := createNodeInvite(t, h, apigen.NodeInvite{Label: "rack 4", MaxUses: apigen.Some(uint32(3)), ExpiresAt: apigen.Some(expiry)})
	material, err := pki.LoadPrimary(h.Secrets)
	if err != nil {
		t.Fatal(err)
	}
	fingerprint, err := certu.CertificatePEMSPKISHA256(material.CACert)
	if err != nil {
		t.Fatal(err)
	}
	ca, err := h.GetV1NodeInvitesClusterCa(enforceCtx(1, false))
	if err != nil || ca.Fingerprint != fingerprint {
		t.Fatalf("GetV1NodeInvitesClusterCa = %+v, %v, want the fingerprint of the cluster CA %q", ca, err, fingerprint)
	}
	link, err := enrollment.ParseInviteLink(enrollment.FormatInviteLink("https://deploy.example.com", created.Token, ca.Fingerprint))
	if err != nil || link.InviteID != created.ID || link.Token != created.Token {
		t.Fatalf("the link of the invite = %+v, %v", link, err)
	}
	row, err := h.Store.Queries().GetNodeInvite(context.Background(), created.ID)
	if err != nil {
		t.Fatal(err)
	}
	_, secret, _ := strings.Cut(created.Token, ".")
	if got := row.Invite; got.Label != "rack 4" || got.MaxUses.Value != 3 || got.Uses != 0 || got.RevokedAt.Present || !got.ExpiresAt.Value.Equal(expiry) || got.LinkKey != secret {
		t.Fatalf("stored invite = %+v", got)
	}
	if a := row.Meta.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER || a.Author != 1 {
		t.Fatalf("the invite is authored by %v %d, want the user 1", a.AuthorKind, a.Author)
	}

	second := createNodeInvite(t, h, apigen.NodeInvite{})
	if second.ID == created.ID || second.Token == created.Token {
		t.Fatalf("a second invite = %+v", second)
	}
	wrong := newEnrolMachine(t, "192.0.2.9")
	if _, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), wrong.request(fmt.Sprintf("%s%d.%s", nodeInviteTokenKind, second.ID, secret), second.ID)); !errors.Is(err, NodeInviteInvalidErr) {
		t.Fatalf("a request with the key of another invite: %v, want NodeInviteInvalidErr", err)
	}
}

func TestANodeInviteIsSentWithItsKeyToAViewerWhoCreatesNodes(t *testing.T) {
	h := newEnrolTestHandler(t)
	created := createNodeInvite(t, h, apigen.NodeInvite{Label: "rack 4"})
	seen := visibleOpening(t, h, enforceCtx(1, false))[apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE]
	invite := seen[created.ID]
	if invite == nil || invite.Value.NodeInvite.Label != "rack 4" {
		t.Fatalf("a cluster admin sees the node invites %+v, want the invite %d", seen, created.ID)
	}
	if got := fmt.Sprintf("%s%d.%s", nodeInviteTokenKind, created.ID, invite.Value.NodeInvite.LinkKey); got != created.Token {
		t.Fatalf("a viewer who creates nodes forms the token %q from the invite it was sent, want %q", got, created.Token)
	}
	ensureTestNode(h.Store, "primary", "primary")
	statetest.WriteUser(h.Store, &apigen.User{ID: 4, Name: apigen.Some("nodeviewer")})
	if _, err := seedGrant(h.Store, ruleGrant(4, allowRule(apigen.AuthzSelector{
		Permissions: exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW),
		Spaces:      exactSpaces(0),
		EntityTypes: exactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE),
		EntityRefs:  allEntityRefs(),
	}))); err != nil {
		t.Fatal(err)
	}
	opening := visibleOpening(t, h, enforceCtx(4, false))
	if len(opening[apigen.CoreEntityType_CORE_ENTITY_NODE]) == 0 {
		t.Fatal("a user who views nodes sees no node")
	}
	if seen := opening[apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE]; len(seen) != 0 {
		t.Fatalf("a user who views nodes and creates none sees the node invites %+v", seen)
	}
	for _, userID := range []uint64{2, 3} {
		if seen := visibleOpening(t, h, enforceCtx(userID, false))[apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE]; len(seen) != 0 {
			t.Fatalf("user %d, who sees no node, sees the node invites %+v", userID, seen)
		}
	}
}

func TestNodeInviteRevokeClosesTheInvite(t *testing.T) {
	h := newEnrolTestHandler(t)
	created := createNodeInvite(t, h, apigen.NodeInvite{})
	first := newEnrolMachine(t, "192.0.2.2")
	first.requested(t, h, created)

	if _, err := h.nodeInvitesRevoke(enforceCtx(2, false), created.ID); !errors.Is(err, state.ErrNodeInviteNotFound) {
		t.Fatalf("a user who sees no node revoked an invite: %v, want ErrNodeInviteNotFound", err)
	}
	if _, err := h.nodeInvitesRevoke(enforceCtx(1, false), created.ID+9); !errors.Is(err, state.ErrNodeInviteNotFound) {
		t.Fatalf("revoke of an invite that does not exist: %v, want ErrNodeInviteNotFound", err)
	}
	stated := statetest.ViewedUpdate(h.Store, nodeInviteEntityT, created.ID, func(v *apigen.CoreEntityValueOneof) {
		v.NodeInvite.RevokedAt, v.NodeInvite.Uses = revokedNow(), 0
	})
	if _, err := h.postWrite(enforceCtx(1, false), &apigen.WriteRequest{OperationGroupID: viewedUpdates, Mutations: []apigen.Mutation{stated}}); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
		t.Fatalf("a revoke that states another count of uses: %v, want ErrViewedUpdateChangesMore", err)
	}
	frame, err := h.nodeInvitesRevoke(enforceCtx(1, false), created.ID)
	if err != nil || frame == nil {
		t.Fatalf("the revoke of a node invite = %+v, %v", frame, err)
	}
	again := func(v *apigen.CoreEntityValueOneof) {
		v.NodeInvite.RevokedAt = apigen.Some(time.Now().Add(time.Minute).Truncate(time.Second))
	}
	if _, err := h.postViewedUpdate(enforceCtx(1, false), nodeInviteEntityT, created.ID, again); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
		t.Fatalf("a second revoke: %v, want ErrViewedUpdateChangesMore", err)
	}
	row, err := h.Store.Queries().GetNodeInvite(context.Background(), created.ID)
	if err != nil || !row.Invite.RevokedAt.Present || row.Invite.Uses != 1 {
		t.Fatalf("revoked invite = %+v, %v", row.Invite, err)
	}

	second := newEnrolMachine(t, "192.0.2.3")
	reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), second.request(created.Token, created.ID))
	if err != nil || reply.Result.Refused == nil {
		t.Fatalf("a request with a revoked invite = %+v, %v, want a refusal", reply, err)
	}
	if g := reply.Result.Refused.Rejection.Value.Group; g == nil || g.Rule != apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED {
		t.Fatalf("refusal = %+v, want the rule of a closed invite", reply.Result.Refused.Rejection.Value)
	}
	if got := second.certificate(t, h).State; got != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_UNKNOWN {
		t.Fatalf("the machine a revoked invite refused is %v, want unknown", got)
	}
	if got := first.certificate(t, h).State; got != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_PENDING {
		t.Fatalf("the machine that asked before the revocation is %v, want pending", got)
	}
}

func TestEnrollmentRequestAdmission(t *testing.T) {
	h := newEnrolTestHandler(t)
	created := createNodeInvite(t, h, apigen.NodeInvite{})
	other := createNodeInvite(t, h, apigen.NodeInvite{})
	machine := newEnrolMachine(t, "192.0.2.2")
	stranger := newEnrolMachine(t, "192.0.2.3")
	before := lastBlockSeq(t, h)

	for name, tc := range map[string]struct {
		change func(r *apigen.NodeEnrollmentRequest)
		want   error
	}{
		"no token":                   {func(r *apigen.NodeEnrollmentRequest) { r.Token = "" }, NodeInviteInvalidErr},
		"a token of no kind":         {func(r *apigen.NodeEnrollmentRequest) { r.Token = "garbage" }, NodeInviteInvalidErr},
		"the token of a user invite": {func(r *apigen.NodeEnrollmentRequest) { r.Token = "i_" + created.Token[2:] }, NodeInviteInvalidErr},
		"another secret":             {func(r *apigen.NodeEnrollmentRequest) { r.Token = created.Token + "x" }, NodeInviteInvalidErr},
		"the secret of another invite": {func(r *apigen.NodeEnrollmentRequest) {
			r.Token = created.Token[:len("n_1.")] + other.Token[len("n_2."):]
		}, NodeInviteInvalidErr},
		"an invite that does not exist": {func(r *apigen.NodeEnrollmentRequest) { r.Token = "n_999.c2VjcmV0" }, NodeInviteInvalidErr},
		"another cluster protocol":      {func(r *apigen.NodeEnrollmentRequest) { r.ClusterProtocolVersion++ }, EnrollmentProtocolMismatchErr},
		"another operation group": {func(r *apigen.NodeEnrollmentRequest) {
			r.Write.OperationGroupID = apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES
		}, EnrollmentWriteGroupErr},
		"no certificate request":                 {func(r *apigen.NodeEnrollmentRequest) { r.CertificateRequest = nil }, EnrollmentInvalidCSRErr},
		"a certificate request of no kind":       {func(r *apigen.NodeEnrollmentRequest) { r.CertificateRequest = []byte("not a request") }, EnrollmentInvalidCSRErr},
		"the certificate request of another key": {func(r *apigen.NodeEnrollmentRequest) { r.CertificateRequest = stranger.csr }, EnrollmentInvalidCSRErr},
	} {
		req := machine.request(created.Token, created.ID)
		tc.change(req)
		if reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), req); !errors.Is(err, tc.want) {
			t.Fatalf("%s: %+v, %v, want %v", name, reply, err, tc.want)
		}
	}
	if created.ID != 1 || other.ID != 2 {
		t.Fatalf("the invites have the ids %d and %d, and the case of another invite's secret assumes 1 and 2", created.ID, other.ID)
	}

	// The invite of the token authors the write, whatever invite the node
	// states.
	crossed := machine.request(created.Token, other.ID)
	reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), crossed)
	if err != nil || reply.Result.Refused == nil {
		t.Fatalf("a node that states another invite than its token = %+v, %v, want a refusal", reply, err)
	}
	if g := reply.Result.Refused.Rejection.Value.Group; g == nil || g.Rule != apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_FORM {
		t.Fatalf("refusal = %+v, want the rule of the form", reply.Result.Refused.Rejection.Value)
	}
	two := machine.request(created.Token, created.ID)
	two.Write.Mutations = append(two.Write.Mutations, two.Write.Mutations[0])
	reply, err = h.PostV1NodesEnrollmentsRequest(machineCtx(), two)
	if err != nil || reply.Result.Refused == nil || reply.Result.Refused.Rejection.Value.Group == nil ||
		reply.Result.Refused.Rejection.Value.Group.Rule != apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_SHAPE {
		t.Fatalf("a write of two nodes = %+v, %v, want the rule of the shape", reply, err)
	}

	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("a refused request wrote a block: %d after %d", after, before)
	}
	if got := machine.certificate(t, h).State; got != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_UNKNOWN {
		t.Fatalf("the machine of refused requests is %v, want unknown", got)
	}
}

func TestEnrollmentRequestWritesAPendingNodeAuthoredByTheInvite(t *testing.T) {
	h := newEnrolTestHandler(t)
	ctx := context.Background()
	created := createNodeInvite(t, h, apigen.NodeInvite{MaxUses: apigen.Some(uint32(2))})
	machine := newEnrolMachine(t, "192.0.2.2")

	reply, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), machine.request(created.Token, created.ID))
	if err != nil || reply.Result.Receipt == nil {
		t.Fatalf("PostV1NodesEnrollmentsRequest = %+v, %v, want a receipt", reply, err)
	}
	row, err := h.Store.Queries().GetNodeRowByIdentifier(ctx, machine.identifier)
	if err != nil {
		t.Fatal(err)
	}
	node := row.Event.Value
	if node.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED || node.Operator.Name != machine.identifier || node.Invite.Value != created.ID {
		t.Fatalf("node = %+v", node)
	}
	if a := row.Event.Meta.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE_INVITE || a.Author != created.ID || a.Version != 1 {
		t.Fatalf("the node is authored by %v %d at version %d, want the invite %d", a.AuthorKind, a.Author, a.Version, created.ID)
	}
	if reply.Result.Receipt.Block.BlockSeq < row.Event.Meta.BlockSeq() {
		t.Fatalf("the receipt is of block %d, before block %d of the node", reply.Result.Receipt.Block.BlockSeq, row.Event.Meta.BlockSeq())
	}
	if status, err := h.Store.Queries().LatestNodeObservedStatus(ctx, row.Event.NodeID); err == nil && status.IsConnected {
		t.Fatalf("the status the primary observed = %+v, want no connection", status)
	}
	if members := nodes.ListNodes(h.Store.Queries()); len(members) != 1 {
		t.Fatalf("a node that asked is listed as a member: %+v", members)
	}
	if invite, err := h.Store.Queries().GetNodeInvite(ctx, created.ID); err != nil || invite.Invite.Uses != 1 {
		t.Fatalf("the invite counts %+v, %v, want one node", invite.Invite, err)
	}
	if got := machine.certificate(t, h); got.State != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_PENDING || got.Enrolled.Present {
		t.Fatalf("the certificate of a node that asked = %+v, want pending and no certificate", got)
	}

	before := lastBlockSeq(t, h)
	again, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), machine.request(created.Token, created.ID))
	if err != nil || again.Result.Refused == nil || again.Result.Refused.Rejection.Value.Laws == nil {
		t.Fatalf("a second request of the machine = %+v, %v, want the refusal of a law", again, err)
	}
	if law := again.Result.Refused.Rejection.Value.Laws.Mutations[0].Violations[0].Law.Law(); law != apigen.LawNodeNodeIdentifier {
		t.Fatalf("the law of the refusal = %v, want the identifier of a node", law)
	}
	if invite, err := h.Store.Queries().GetNodeInvite(ctx, created.ID); err != nil || invite.Invite.Uses != 1 || lastBlockSeq(t, h) != before {
		t.Fatalf("a refused repeat spent the invite or wrote a block: %+v, %v", invite.Invite, err)
	}

	newEnrolMachine(t, "192.0.2.3").requested(t, h, created)
	third := newEnrolMachine(t, "192.0.2.4")
	full, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), third.request(created.Token, created.ID))
	if err != nil || full.Result.Refused == nil || full.Result.Refused.Rejection.Value.Group == nil ||
		full.Result.Refused.Rejection.Value.Group.Rule != apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED {
		t.Fatalf("a third node of an invite for two = %+v, %v, want the rule of a closed invite", full, err)
	}
}

func verifyNodeCertificate(t *testing.T, enrolled apigen.NodeEnrolled, machine enrolMachine) {
	t.Helper()
	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM(enrolled.CaCertificate) {
		t.Fatal("the cluster CA of the answer is no certificate")
	}
	block, _ := pem.Decode(enrolled.NodeCertificate)
	if block == nil {
		t.Fatal("the node certificate is no PEM")
	}
	cert, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := cert.Verify(x509.VerifyOptions{Roots: roots, KeyUsages: []x509.ExtKeyUsage{x509.ExtKeyUsageAny}}); err != nil {
		t.Fatalf("the node certificate is not signed by the cluster CA: %v", err)
	}
	if cert.Subject.CommonName != machine.identifier {
		t.Fatalf("the node certificate is for %q, want %q", cert.Subject.CommonName, machine.identifier)
	}
	if _, err := tls.X509KeyPair(enrolled.NodeCertificate, machine.keyPEM); err != nil {
		t.Fatalf("the node certificate is not for the key of the machine: %v", err)
	}
}

func TestEnrollmentCertificateFollowsTheStatusOfTheNode(t *testing.T) {
	h := newEnrolTestHandler(t)
	admin := enforceCtx(1, false)
	created := createNodeInvite(t, h, apigen.NodeInvite{})
	machine := newEnrolMachine(t, "192.0.2.2")

	if got := machine.certificate(t, h); got.State != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_UNKNOWN || got.Enrolled.Present {
		t.Fatalf("a machine that never asked = %+v, want unknown", got)
	}
	for name, req := range map[string]*apigen.NodeCertificateRequest{
		"another cluster protocol":         {CertificateRequest: machine.csr, ClusterProtocolVersion: apigen.ClusterProtocolVersion + 1},
		"a certificate request of no kind": {CertificateRequest: []byte("not a request"), ClusterProtocolVersion: apigen.ClusterProtocolVersion},
		"no certificate request":           {ClusterProtocolVersion: apigen.ClusterProtocolVersion},
	} {
		if reply, err := h.PostV1NodesEnrollmentsCertificate(machineCtx(), req); err == nil {
			t.Fatalf("%s: answered with %+v", name, reply)
		}
	}

	nodeID, _ := machine.requested(t, h, created)
	before := lastBlockSeq(t, h)
	if got := machine.certificate(t, h); got.State != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_PENDING || got.Enrolled.Present {
		t.Fatalf("a machine that asked = %+v, want pending", got)
	}

	if _, err := h.nodesAccept(admin, nodeID, "worker-1"); err != nil {
		t.Fatalf("the accept: %v", err)
	}
	accepted := lastBlockSeq(t, h)
	got := machine.certificate(t, h)
	if got.State != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_ACCEPTED || !got.Enrolled.Present {
		t.Fatalf("an accepted machine = %+v, want its certificate", got)
	}
	if got.Enrolled.Value.NodeID != nodeID || got.Enrolled.Value.NodeName != "worker-1" {
		t.Fatalf("enrolled = node %d %q, want node %d worker-1", got.Enrolled.Value.NodeID, got.Enrolled.Value.NodeName, nodeID)
	}
	verifyNodeCertificate(t, got.Enrolled.Value, machine)
	verifyNodeCertificate(t, machine.certificate(t, h).Enrolled.Value, machine)
	if lastBlockSeq(t, h) != accepted || accepted != before+1 {
		t.Fatalf("the accept is not one block, or a question for the certificate wrote one: %d, %d, %d", before, accepted, lastBlockSeq(t, h))
	}
	if stranger := newEnrolMachine(t, "192.0.2.9"); stranger.certificate(t, h).State != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_UNKNOWN {
		t.Fatal("a machine with another key was answered as a node of the cluster")
	}

	rejected := newEnrolMachine(t, "192.0.2.3")
	rejectedID, _ := rejected.requested(t, h, created)
	if _, err := h.nodesReject(admin, rejectedID); err != nil {
		t.Fatalf("the reject: %v", err)
	}
	if got := rejected.certificate(t, h); got.State != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_REJECTED || got.Enrolled.Present {
		t.Fatalf("a rejected machine = %+v, want rejected and no certificate", got)
	}

	if _, err := h.nodesEvict(admin, nodeID); err != nil {
		t.Fatalf("the eviction: %v", err)
	}
	if got := machine.certificate(t, h); got.State != apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_REJECTED || got.Enrolled.Present {
		t.Fatalf("an evicted machine = %+v, want rejected and no certificate", got)
	}
}

func TestEnrollmentAcceptMakesAMemberWithItsSystemDeployments(t *testing.T) {
	h := newEnrolTestHandler(t)
	ctx := context.Background()
	admin := enforceCtx(1, false)
	created := createNodeInvite(t, h, apigen.NodeInvite{})
	machine := newEnrolMachine(t, "192.0.2.2")
	nodeID, _ := machine.requested(t, h, created)
	accept := func(ctx apigen.Context, name string) error {
		_, err := h.nodesAccept(ctx, nodeID, name)
		return err
	}
	stale := statetest.Accepted(h.Store, nodeID, "worker-1")
	stale.Header.Version--

	before := lastBlockSeq(t, h)
	for _, userID := range []uint64{2, 3} {
		if err := accept(enforceCtx(userID, false), "worker-1"); !accessRefused(err) {
			t.Fatalf("user %d accepted a node: %v, want an access refusal", userID, err)
		}
		if _, err := h.nodesReject(enforceCtx(userID, false), nodeID); !accessRefused(err) {
			t.Fatalf("user %d rejected a node: %v, want an access refusal", userID, err)
		}
	}
	if err := accept(admin, " worker-1 "); !brokenLaw(err, apigen.LawLabelTrimmed) {
		t.Fatalf("accept under a name with space around it: %v, want the law of a label", err)
	}
	if err := accept(admin, "primary"); !brokenLaw(err, apigen.LawNodeNodeName) {
		t.Fatalf("accept under the name of the primary: %v, want the law of the node name", err)
	}
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{stale}}); !errors.Is(err, state.ErrVersion) {
		t.Fatalf("accept at the version of an older node: %v, want a stale refusal", err)
	}
	unenrolled := statetest.Accepted(h.Store, nodeID, "worker-1")
	unenrolled.Entity().Value.Node.Operator.EnrolledTime = apigen.Maybe[time.Time]{}
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{unenrolled}}); !errors.Is(err, laws.ErrNodeEnrolledTime) {
		t.Fatalf("accept with no time of the enrolment: %v, want ErrNodeEnrolledTime", err)
	}
	if lastBlockSeq(t, h) != before {
		t.Fatalf("a refused accept wrote a block: %d after %d", lastBlockSeq(t, h), before)
	}
	if err := accept(admin, "worker-1"); err != nil {
		t.Fatalf("accept: %v", err)
	}
	if lastBlockSeq(t, h) != before+1 {
		t.Fatalf("the accept is not one block: %d after %d", lastBlockSeq(t, h), before)
	}

	row, err := h.Store.Queries().GetNodeRowByID(ctx, nodeID)
	if err != nil {
		t.Fatal(err)
	}
	if row.Event.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL || row.Event.Value.Operator.Name != "worker-1" || !row.Event.Value.Operator.EnrolledTime.Present {
		t.Fatalf("accepted node = %+v", row.Event.Value)
	}
	if a := row.Event.Meta.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER || a.Author != 1 {
		t.Fatalf("the accept is authored by %v %d, want the user 1", a.AuthorKind, a.Author)
	}
	if software := row.Event.Value.Software; !software.Present || software.Value.Net.Version != statetest.Software().Net.Version {
		t.Fatalf("the accepted node states the software %+v", software)
	}
	records, err := h.Store.Queries().ListActiveDeployments(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if len(records) != 0 {
		t.Fatalf("the accept wrote the deployments %+v", records)
	}

	later := statetest.NodeUpdate(h.Store, nodeID, func(n *apigen.Node) {
		n.Operator.EnrolledTime = apigen.Some(n.Operator.EnrolledTime.Value.Add(time.Second))
	})
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{later}}); !errors.Is(err, laws.ErrFixed) {
		t.Fatalf("a second accept: %v, want the refusal of a change of the time of the enrolment", err)
	}
	if _, err := h.nodesReject(admin, nodeID); !errors.Is(err, laws.ErrNodeNotMember) {
		t.Fatalf("reject of a member: %v, want the rule of a change of the status of a node", err)
	}
}

func TestEnrollmentRejectClosesTheRequest(t *testing.T) {
	h := newEnrolTestHandler(t)
	admin := enforceCtx(1, false)
	created := createNodeInvite(t, h, apigen.NodeInvite{MaxUses: apigen.Some(uint32(1))})
	machine := newEnrolMachine(t, "192.0.2.2")
	nodeID, _ := machine.requested(t, h, created)

	frame, err := h.nodesReject(admin, nodeID)
	if err != nil || frame == nil {
		t.Fatalf("the reject = %+v, %v", frame, err)
	}
	row, err := h.Store.Queries().GetNodeRowByID(context.Background(), nodeID)
	if err != nil || row.Event.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED {
		t.Fatalf("rejected node = %+v, %v", row.Event.Value, err)
	}
	if _, err := h.nodesAccept(admin, nodeID, "worker-1"); !errors.Is(err, laws.ErrNodeNotMember) {
		t.Fatalf("accept of a rejected node: %v, want the rule of a change of the status of a node", err)
	}

	// The key of the machine asks no second time, and the rejection gives
	// the invite nothing back.
	again, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), machine.request(created.Token, created.ID))
	if err != nil || again.Result.Refused == nil {
		t.Fatalf("a request of a rejected machine = %+v, %v, want a refusal", again, err)
	}
	next := newEnrolMachine(t, "192.0.2.3")
	full, err := h.PostV1NodesEnrollmentsRequest(machineCtx(), next.request(created.Token, created.ID))
	if err != nil || full.Result.Refused == nil || full.Result.Refused.Rejection.Value.Group == nil ||
		full.Result.Refused.Rejection.Value.Group.Rule != apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED {
		t.Fatalf("another machine with an invite for one node, after a rejection = %+v, %v, want the rule of a closed invite", full, err)
	}
}
