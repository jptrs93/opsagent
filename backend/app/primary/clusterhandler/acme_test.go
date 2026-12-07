package clusterhandler

import (
	"context"
	"net/netip"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeissue"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestTheWriteOfANodeIsSubmittedAsThatNode(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	node := acceptTestSecondary(t, store, "secondary-id")
	other := acceptTestSecondary(t, store, "other-id")
	nodes.Connected(store, node.ID, "", time.Now())
	statetest.SealInTheClear(store)
	session := func(id uint64, identifier string) *Session {
		return newSession(context.Background(), func() {}, id, identifier, instancePredicateForNode(id), store, &sessionNetMapProvider{})
	}
	sessions := map[string]*Session{node.Identifier: session(node.ID, node.Identifier), other.Identifier: session(other.ID, other.Identifier)}
	seq := uint64(0)
	create := func() uint64 {
		id, err := acmeissue.Create(context.Background(), store, acmeissue.NewAttempt{
			Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: node.ID, AnsweringNodes: []uint64{node.ID},
		})
		if err != nil {
			t.Fatal(err)
		}
		return id
	}
	id := create()
	read := func() *pq.AcmeIssuanceAttemptEvent {
		row, err := store.Queries().GetAcmeIssuanceAttempt(context.Background(), id)
		if err != nil {
			t.Fatal(err)
		}
		return row
	}
	// state states a write over the session of the node of the identifier
	// and returns the refusal.
	state := func(identifier string, group apigen.OperationGroup, mutations []apigen.Mutation) apigen.OperationRejectionValueOneof {
		t.Helper()
		seq++
		sess := sessions[identifier]
		sess.handleWrite(&apigen.NodeWrite{Seq: seq, Write: apigen.WriteRequest{OperationGroupID: group, Mutations: mutations}})
		msg := <-sess.outbox
		if !msg.WriteReply.Present || msg.WriteReply.Value.Seq != seq {
			t.Fatalf("write %d was answered with %+v", seq, msg)
		}
		return msg.WriteReply.Value.Refused.Value.Rejection.Value
	}
	// write states the attempt as the state holds it with what change makes
	// of it.
	write := func(identifier string, change func(*apigen.AcmeIssuanceAttempt)) apigen.OperationRejectionValueOneof {
		t.Helper()
		row := read()
		attempt := row.Value
		change(&attempt)
		return state(identifier, apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT, []apigen.Mutation{apigen.AcmeIssuanceAttemptUpdateOf(row.Meta.Authorship.Version+1, attempt)})
	}
	// certificate states a certificate of hostname for the attempt.
	certificate := func(identifier, hostname string) apigen.OperationRejectionValueOneof {
		t.Helper()
		chain, key := statetest.Certificate(hostname, time.UnixMilli(1_800_000_000_000), time.UnixMilli(1_800_000_000_000).Add(time.Hour))
		return state(identifier, apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_CERTIFICATE, statetest.AcmeCertificateWrite(store, id, chain, key))
	}
	challenge := func(a *apigen.AcmeIssuanceAttempt) {
		a.State = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED
		a.Challenge = apigen.Some(apigen.AcmeChallengeAnswer{Token: "token", KeyAuthorization: "token.k"})
	}
	failure := func(a *apigen.AcmeIssuanceAttempt) {
		a.State = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
		a.Failure = apigen.Some(apigen.AcmeIssuanceFailure{Reason: "dns", RetryAfter: time.UnixMilli(read().Meta.Acceptance.Time)})
	}
	if r := write(other.Identifier, challenge); r.Access == nil {
		t.Fatalf("a challenge from a node the attempt does not name: %+v, want an access refusal", r)
	}
	if r := write(node.Identifier, func(a *apigen.AcmeIssuanceAttempt) { challenge(a); a.Challenge.Value.Token = "" }); r.Laws == nil {
		t.Fatalf("a challenge with no token: %+v, want a refusal for a law", r)
	}
	if r := write(node.Identifier, challenge); r != (apigen.OperationRejectionValueOneof{}) {
		t.Fatalf("the challenge of the initiator: %+v", r)
	}
	if r := write(node.Identifier, func(a *apigen.AcmeIssuanceAttempt) {
		a.ReadyReports = []apigen.AcmeChallengeReadyReport{{Node: node.ID, Time: time.UnixMilli(1)}}
	}); r != (apigen.OperationRejectionValueOneof{}) {
		t.Fatalf("the ready entry of the answering node: %+v", r)
	}
	if got := read().Value.State; got != apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY {
		t.Fatalf("state = %v after the entry of the one answering node, want ready", got)
	}
	if r := certificate(node.Identifier, "other.example.test"); r.Group == nil || r.Group.Rule != apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_INVALID {
		t.Fatalf("a certificate of another hostname: %+v, want the rule of the certificate", r)
	}
	if r := write(other.Identifier, failure); r.Access == nil {
		t.Fatalf("a failure from another node: %+v, want an access refusal", r)
	}
	if r := write(node.Identifier, failure); r != (apigen.OperationRejectionValueOneof{}) {
		t.Fatalf("the failure of the initiator: %+v", r)
	}
	if r := write(node.Identifier, func(a *apigen.AcmeIssuanceAttempt) { a.Failure.Value.Reason = "again" }); r.Laws == nil {
		t.Fatalf("a failure on a closed attempt: %+v, want a refusal for a law", r)
	}
	if got := read().Value.Failure.Value.Reason; got != "dns" {
		t.Fatalf("failure reason = %q", got)
	}

	id = create()
	if r := certificate(other.Identifier, "app.example.test"); r.Access == nil {
		t.Fatalf("a certificate from a node the attempt does not name: %+v, want an access refusal", r)
	}
	if r := certificate(node.Identifier, "app.example.test"); r != (apigen.OperationRejectionValueOneof{}) {
		t.Fatalf("the certificate of the initiator: %+v", r)
	}
	issued := read().Value
	if issued.State != apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED || issued.Certificate.Value.Secret.Version != 1 {
		t.Fatalf("the attempt after its certificate = %+v", issued)
	}
	if _, err := store.Queries().GetSecretVersionJoined(context.Background(), issued.Certificate.Value.Secret.Ref()); err != nil {
		t.Fatalf("the secret the certificate names: %v", err)
	}
}
