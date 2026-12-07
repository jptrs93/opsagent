package state_test

import (
	"context"
	"errors"
	"net/netip"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const enrollmentGroup = apigen.OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST

func enrollmentStore(t *testing.T) *state.Engine {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	statetest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	return store
}

func enrollmentReported(identifier, underlay string) apigen.NodeReported {
	return apigen.NodeReported{Identifier: identifier, UnderlayAddress: apigen.AddrOf(netip.MustParseAddr(underlay)),
		HostAddresses: []apigen.IpAddress{apigen.AddrOf(netip.MustParseAddr("192.0.2.7")), apigen.AddrOf(netip.MustParseAddr("192.0.2.3"))}}
}

func submitEnrollment(store *state.Engine, op state.Operation) (*state.Receipt, error) {
	return store.Submit(context.Background(), op).Wait(context.Background())
}

func rejectionOf(t *testing.T, err error) apigen.OperationRejectionValueOneof {
	t.Helper()
	var refused *state.OperationError
	if !errors.As(err, &refused) {
		t.Fatalf("the write was not refused: %v", err)
	}
	rejection, ok := refused.Rejection()
	if !ok {
		t.Fatalf("the refusal has no class: %v", err)
	}
	return rejection.Rejection.Value
}

func wantGroupRule(t *testing.T, err error, rule apigen.GroupRule) {
	t.Helper()
	got := rejectionOf(t, err)
	if got.Group == nil || got.Group.Group != enrollmentGroup || got.Group.Rule != rule {
		t.Fatalf("refusal = %+v (%v), want the rule %v of the group", got, err, rule)
	}
}

func wantLaw(t *testing.T, err error, law apigen.Law) {
	t.Helper()
	got := rejectionOf(t, err)
	if got.Laws == nil || len(got.Laws.Mutations) != 1 || len(got.Laws.Mutations[0].Violations) != 1 ||
		got.Laws.Mutations[0].Violations[0].Law.Law() != law {
		t.Fatalf("refusal = %+v (%v), want the law %v", got, err, law)
	}
}

func inviteOf(t *testing.T, store *state.Engine, id uint64) apigen.NodeInvite {
	t.Helper()
	row, err := store.Queries().GetNodeInvite(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	return row.Invite
}

func TestEnrollmentRequestCreatesAPendingNodeAndCountsTheInvite(t *testing.T) {
	store := enrollmentStore(t)
	invite := statetest.NodeInvite(store, apigen.NodeInvite{Label: "rack 4", MaxUses: apigen.Some(uint32(2))})
	before := store.Head().Block.BlockSeq

	nodeID, blockSeq, err := statetest.RequestEnrollmentBy(store, invite, enrollmentReported("machine-a", "192.0.2.10"))
	if err != nil {
		t.Fatalf("request for enrolment: %v", err)
	}
	if blockSeq != before+1 {
		t.Fatalf("the request is in block %d, want one block after %d", blockSeq, before)
	}
	row, err := store.Queries().GetNodeRowByID(context.Background(), nodeID)
	if err != nil {
		t.Fatal(err)
	}
	node := row.Event.Value
	if node.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED || node.Operator.Name != "machine-a" ||
		node.Reported.Identifier != "machine-a" || node.Invite.Value != invite || node.Operator.EnrolledTime.Present {
		t.Fatalf("node = %+v", node)
	}
	if got := node.Reported.HostAddresses; len(got) != 2 || got[0].Addr().String() != "192.0.2.3" {
		t.Fatalf("host addresses = %v", got)
	}
	if a := row.Event.Meta.Authorship; a.Version != 1 || a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE_INVITE || a.Author != invite {
		t.Fatalf("the node is authored by %v %d at version %d, want the invite %d at version 1", a.AuthorKind, a.Author, a.Version, invite)
	}
	if got := inviteOf(t, store, invite); got.Uses != 1 {
		t.Fatalf("the invite counts %d nodes, want 1", got.Uses)
	}

	blocks, err := store.Queries().Blocks(context.Background(), blockSeq-1, blockSeq)
	if err != nil || len(blocks) != 1 {
		t.Fatalf("reading block %d: %v", blockSeq, err)
	}
	events := blocks[0].Core.Value.Events
	if len(events) != 2 {
		t.Fatalf("the block holds %d core events, want the event of the invite and the event of the primary", len(events))
	}
	if h := events[0].Header; h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE_INVITE || h.Author != invite || h.OperationGroupID != enrollmentGroup ||
		len(events[0].Mutations) != 1 || events[0].Mutations[0].Type() != apigen.CoreEntityType_CORE_ENTITY_NODE {
		t.Fatalf("the first event = %+v", events[0])
	}
	if h := events[1].Header; h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || h.Author != store.Self().ID ||
		len(events[1].Mutations) != 1 || events[1].Mutations[0].Type() != apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE {
		t.Fatalf("the second event = %+v", events[1])
	}

	store.View(func() {
		trees := store.Trees()
		for _, ref := range []statetree.Ref{statetree.Node(nodeID), statetree.NodeInvite(invite)} {
			if _, ok := trees.Forest.Leaf(ref); !ok {
				t.Fatalf("the core tree holds no leaf at %v", ref)
			}
		}
	})
}

func TestEnrollmentRequestOfAKnownIdentifierIsRefusedAndSpendsNothing(t *testing.T) {
	store := enrollmentStore(t)
	invite := statetest.NodeInvite(store, apigen.NodeInvite{MaxUses: apigen.Some(uint32(3))})
	if _, _, err := statetest.RequestEnrollmentBy(store, invite, enrollmentReported("machine-a", "192.0.2.10")); err != nil {
		t.Fatal(err)
	}
	before := store.Head().Block.BlockSeq

	_, _, err := statetest.RequestEnrollmentBy(store, invite, enrollmentReported("machine-a", "192.0.2.11"))
	wantLaw(t, err, apigen.LawNodeNodeIdentifier)
	_, _, err = statetest.RequestEnrollmentBy(store, invite, enrollmentReported("primary", "192.0.2.12"))
	wantLaw(t, err, apigen.LawNodeNodeIdentifier)

	if got := inviteOf(t, store, invite); got.Uses != 1 {
		t.Fatalf("the invite counts %d nodes after refused requests, want 1", got.Uses)
	}
	if store.Head().Block.BlockSeq != before {
		t.Fatalf("a refused request wrote a block: %d after %d", store.Head().Block.BlockSeq, before)
	}
}

func TestEnrollmentRequestOfANameThatIsTakenIsRefused(t *testing.T) {
	store := enrollmentStore(t)
	statetest.EnsureNode(store, "machine-b", "other", netip.MustParseAddr("192.0.2.20"), "")
	invite := statetest.NodeInvite(store, apigen.NodeInvite{})
	_, _, err := statetest.RequestEnrollmentBy(store, invite, enrollmentReported("machine-b", "192.0.2.10"))
	wantLaw(t, err, apigen.LawNodeNodeName)
}

func TestEnrollmentRequestIsRefusedOnceTheInviteIsClosed(t *testing.T) {
	store := enrollmentStore(t)
	ctx := context.Background()

	limited := statetest.NodeInvite(store, apigen.NodeInvite{MaxUses: apigen.Some(uint32(1))})
	if _, _, err := statetest.RequestEnrollmentBy(store, limited, enrollmentReported("machine-a", "192.0.2.10")); err != nil {
		t.Fatal(err)
	}
	_, _, err := statetest.RequestEnrollmentBy(store, limited, enrollmentReported("machine-b", "192.0.2.11"))
	wantGroupRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED)

	expired := statetest.NodeInvite(store, apigen.NodeInvite{ExpiresAt: apigen.Some(time.Now().Add(-time.Minute))})
	_, _, err = statetest.RequestEnrollmentBy(store, expired, enrollmentReported("machine-c", "192.0.2.12"))
	wantGroupRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED)

	revoked := statetest.NodeInvite(store, apigen.NodeInvite{})
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		row, err := q.GetNodeInvite(ctx, revoked)
		if err != nil {
			return err
		}
		row.Invite.RevokedAt = apigen.Some(b.Now())
		b.Apply(ctx, pq.NodeInviteMutation(pq.Update, revoked, row.Invite))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	_, _, err = statetest.RequestEnrollmentBy(store, revoked, enrollmentReported("machine-d", "192.0.2.13"))
	wantGroupRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED)

	open := statetest.NodeInvite(store, apigen.NodeInvite{ExpiresAt: apigen.Some(time.Now().Add(time.Hour))})
	if _, _, err := statetest.RequestEnrollmentBy(store, open, enrollmentReported("machine-e", "192.0.2.14")); err != nil {
		t.Fatalf("a request with an invite before its expiry: %v", err)
	}
}

func TestEnrollmentRequestKeepsItsBudgetSpentAfterARejection(t *testing.T) {
	store := enrollmentStore(t)
	ctx := context.Background()
	invite := statetest.NodeInvite(store, apigen.NodeInvite{MaxUses: apigen.Some(uint32(1))})
	nodeID, _, err := statetest.RequestEnrollmentBy(store, invite, enrollmentReported("machine-a", "192.0.2.10"))
	if err != nil {
		t.Fatal(err)
	}
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		row, err := q.GetNodeRowByID(ctx, nodeID)
		if err != nil {
			return err
		}
		row.Event.Value.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED
		b.Apply(ctx, pq.NodeMutation(pq.Update, &row.Event.Value))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	_, _, err = statetest.RequestEnrollmentBy(store, invite, enrollmentReported("machine-b", "192.0.2.11"))
	wantGroupRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED)
	if got := inviteOf(t, store, invite); got.Uses != 1 {
		t.Fatalf("the invite counts %d nodes, want 1", got.Uses)
	}
}

func TestEnrollmentRequestShapeAndForm(t *testing.T) {
	store := enrollmentStore(t)
	invite := statetest.NodeInvite(store, apigen.NodeInvite{})
	node := func(change func(n *apigen.Node)) apigen.Node {
		n := statetest.EnrollmentNode(invite, enrollmentReported("machine-a", "192.0.2.10"))
		change(&n)
		return n
	}
	form := map[string]func(n *apigen.Node){
		"a member":              func(n *apigen.Node) { n.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL },
		"another name":          func(n *apigen.Node) { n.Operator.Name = "chosen" },
		"the role of a primary": func(n *apigen.Node) { n.Operator.Roles = []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_PRIMARY} },
		"no role":               func(n *apigen.Node) { n.Operator.Roles = nil },
		"a time of enrolment":   func(n *apigen.Node) { n.Operator.EnrolledTime = apigen.Some(time.Now()) },
		"no invite":             func(n *apigen.Node) { n.Invite = apigen.Maybe[uint64]{} },
		"another invite":        func(n *apigen.Node) { n.Invite = apigen.Some(invite + 1) },
		"a key that is no key":  func(n *apigen.Node) { n.Reported.WgPublicKey = "not a key" },
		"a key with a space":    func(n *apigen.Node) { n.Reported.WgPublicKey += " " },
		"host addresses unsorted": func(n *apigen.Node) {
			n.Reported.HostAddresses[0], n.Reported.HostAddresses[1] = n.Reported.HostAddresses[1], n.Reported.HostAddresses[0]
		},
		"a host address twice": func(n *apigen.Node) {
			n.Reported.HostAddresses = append(n.Reported.HostAddresses, n.Reported.HostAddresses[1])
		},
		"a mapped underlay address": func(n *apigen.Node) {
			mapped := netip.MustParseAddr("::ffff:192.0.2.10").As16()
			n.Reported.UnderlayAddress = apigen.IpAddress{Value: apigen.IpAddressValueOneof{Ipv6: &apigen.IPv6Address{Octets: mapped[:]}}}
		},
	}
	for name, change := range form {
		_, err := submitEnrollment(store, statetest.EnrollmentOperation(invite, node(change)))
		if err == nil {
			t.Fatalf("%s: the request was written", name)
		}
		got := rejectionOf(t, err)
		if got.Group == nil || got.Group.Rule != apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_FORM {
			t.Fatalf("%s: refusal = %+v (%v), want the form rule", name, got, err)
		}
	}

	unknown := node(func(n *apigen.Node) { n.Reported.HostAddresses = nil })
	if _, err := submitEnrollment(store, statetest.EnrollmentOperation(invite, unknown)); err != nil {
		t.Fatalf("a request of a machine that could not list its addresses: %v", err)
	}

	valid := statetest.EnrollmentNode(invite, enrollmentReported("machine-b", "192.0.2.11"))
	two := statetest.EnrollmentOperation(invite, valid)
	two.Mutations = append(two.Mutations, two.Mutations[0])
	_, err := submitEnrollment(store, two)
	wantGroupRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_SHAPE)

	update := statetest.EnrollmentOperation(invite, valid)
	update.Mutations[0].Header.Kind = apigen.MutationKind_MUTATION_KIND_UPDATE
	_, err = submitEnrollment(store, update)
	wantGroupRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_SHAPE)

	other := statetest.EnrollmentOperation(invite, valid)
	other.Mutations[0] = apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_SPACE, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Space: &apigen.Space{Name: "s"}}})
	_, err = submitEnrollment(store, other)
	wantGroupRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_SHAPE)

	for name, change := range map[string]func(op *state.Operation){
		"no mutation":       func(op *state.Operation) { op.Mutations = nil },
		"an id":             func(op *state.Operation) { op.Mutations[0].Header.EntityID = 9 },
		"another version":   func(op *state.Operation) { op.Mutations[0].Header.Version = 2 },
		"an id in the body": func(op *state.Operation) { op.Mutations[0].Body.Payload.Value.Value.Node.ID = 9 },
		"no body":           func(op *state.Operation) { op.Mutations[0].Body.Payload = apigen.Maybe[apigen.CoreEntity]{} },
	} {
		op := statetest.EnrollmentOperation(invite, valid)
		change(&op)
		_, err := submitEnrollment(store, op)
		if err == nil {
			t.Fatalf("%s: the request was written", name)
		}
		if got := rejectionOf(t, err); got.Malformed == nil {
			t.Fatalf("%s: refusal = %+v (%v), want a malformed write", name, got, err)
		}
	}

	empty := statetest.EnrollmentOperation(invite, node(func(n *apigen.Node) { n.Operator.Name, n.Reported.Identifier = "", "" }))
	_, err = submitEnrollment(store, empty)
	wantLaw(t, err, apigen.LawLabelNotEmpty)
}

func TestEnrollmentRequestOfAnotherAddressFamilyIsRefused(t *testing.T) {
	store := enrollmentStore(t)
	invite := statetest.NodeInvite(store, apigen.NodeInvite{})
	_, _, err := statetest.RequestEnrollmentBy(store, invite, enrollmentReported("machine-a", "2001:db8::10"))
	wantGroupRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_UNDERLAY_FAMILY)
}

func TestEnrollmentRequestIsWrittenByANodeInviteAlone(t *testing.T) {
	store := enrollmentStore(t)
	invite := statetest.NodeInvite(store, apigen.NodeInvite{})
	node := statetest.EnrollmentNode(invite, enrollmentReported("machine-a", "192.0.2.10"))
	for name, author := range map[string]apigen.Author{
		"a user":        apigen.UserAuthor(invite),
		"the primary":   {Kind: apigen.AuthorKind_AUTHOR_KIND_NODE, ID: invite},
		"a user invite": apigen.UserInviteAuthor(invite),
	} {
		op := statetest.EnrollmentOperation(invite, node)
		op.Author = author
		_, err := submitEnrollment(store, op)
		if err == nil {
			t.Fatalf("%s wrote a request for enrolment", name)
		}
		if got := rejectionOf(t, err); got.Access == nil {
			t.Fatalf("%s: refusal = %+v (%v), want an access refusal", name, got, err)
		}
	}
	missing := statetest.EnrollmentNode(invite+5, enrollmentReported("machine-a", "192.0.2.10"))
	_, err := submitEnrollment(store, statetest.EnrollmentOperation(invite+5, missing))
	if err == nil {
		t.Fatal("an invite that does not exist wrote a request for enrolment")
	}
	if got := rejectionOf(t, err); got.Access == nil {
		t.Fatalf("refusal = %+v (%v), want an access refusal", got, err)
	}
}

// A database of the release before node invites holds two times of a
// request on each node, a flag of unknown host addresses, and no invite. An
// open drops and adds the columns.
