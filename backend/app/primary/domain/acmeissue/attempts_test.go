package acmeissue

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"net/netip"
	"path/filepath"
	"reflect"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeattempts"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	http01    = apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01
	tlsAlpn01 = apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01
)

var testTime = time.UnixMilli(1_800_000_000_000)

const certificateGroup = apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_CERTIFICATE

type fixture struct {
	t     *testing.T
	store *state.Engine
	nodes map[string]uint64
}

func newFixture(t *testing.T, names ...string) *fixture {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	statetest.SealInTheClear(store)
	f := &fixture{t: t, store: store, nodes: map[string]uint64{}}
	for _, name := range names {
		f.addNode(name)
		f.connect(name, true)
	}
	return f
}

func (f *fixture) addNode(name string) {
	f.t.Helper()
	ctx := context.Background()
	err := state.Write(f.store, f.store.Self(), func(q *pq.Queries, b *state.Block) error {
		row, err := q.NewNode(ctx, apigen.Node{Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
			Operator: apigen.NodeOperator{Name: name, Roles: []apigen.NodeRole{nodes.NodeRoleSecondary}},
			Reported: apigen.NodeReported{Identifier: name, UnderlayAddress: apigen.AddrOf(netip.MustParseAddr("192.0.2.1"))}})
		if err != nil {
			return err
		}
		f.nodes[name] = row.Event.NodeID
		b.Apply(ctx, pq.NodeMutation(pq.Create, &row.Event.Value))
		return nil
	})
	if err != nil {
		f.t.Fatalf("adding node %s: %v", name, err)
	}
}

func (f *fixture) connect(name string, connected bool) {
	if connected {
		nodes.Connected(f.store, f.nodes[name], "", testTime)
		return
	}
	nodes.Disconnected(f.store, f.nodes[name])
}

func (f *fixture) create(hostname string, attempt uint32, initiator string, answering ...string) uint64 {
	f.t.Helper()
	ids := make([]uint64, 0, len(answering))
	for _, name := range answering {
		ids = append(ids, f.nodes[name])
	}
	id, err := Create(context.Background(), f.store, NewAttempt{Hostname: hostname, Attempt: attempt, Method: http01, Initiator: f.nodes[initiator], AnsweringNodes: ids})
	if err != nil {
		f.t.Fatalf("creating attempt for %s: %v", hostname, err)
	}
	return id
}

func (f *fixture) get(id uint64) apigen.AcmeIssuanceAttempt {
	f.t.Helper()
	row, err := f.store.Queries().GetAcmeIssuanceAttempt(context.Background(), id)
	if err != nil {
		f.t.Fatalf("reading attempt %d: %v", id, err)
	}
	return row.Value
}

func (f *fixture) ids(hostname string) []uint64 {
	f.t.Helper()
	rows, err := f.store.Queries().AcmeIssuanceAttemptsOfHostname(context.Background(), hostname)
	if err != nil {
		f.t.Fatal(err)
	}
	out := make([]uint64, 0, len(rows))
	for _, row := range rows {
		out = append(out, row.AttemptID)
	}
	return out
}

func (f *fixture) report(id uint64, node string, change func(*apigen.AcmeIssuanceAttempt)) error {
	return statetest.AcmeReport(f.store, f.nodes[node], id, change)
}

func (f *fixture) postAnswer(id uint64, node, token, keyAuthorization string) error {
	return f.report(id, node, func(a *apigen.AcmeIssuanceAttempt) {
		a.State = stateChallengePosted
		a.Challenge = apigen.Some(apigen.AcmeChallengeAnswer{Token: token, KeyAuthorization: keyAuthorization})
	})
}

func (f *fixture) post(id uint64, node string) error {
	return f.postAnswer(id, node, "tok", "tok.thumb")
}

func (f *fixture) ready(id uint64, node string) error {
	return f.report(id, node, func(a *apigen.AcmeIssuanceAttempt) {
		a.ReadyReports = append(slices.Clone(a.ReadyReports), apigen.AcmeChallengeReadyReport{Node: f.nodes[node], Time: testTime.Add(time.Second)})
	})
}

func (f *fixture) fail(id uint64, node, reason string, retryAfter time.Time) error {
	return f.report(id, node, func(a *apigen.AcmeIssuanceAttempt) {
		a.State, a.Failure = stateFailed, apigen.Some(apigen.AcmeIssuanceFailure{Reason: reason, RetryAfter: retryAfter})
	})
}

// written is the time of the last write of an attempt.
func (f *fixture) written(id uint64) time.Time {
	return time.UnixMilli(f.row(id).Meta.Acceptance.Time)
}

// wantRule fails the test unless err is the refusal of a write for the
// rule of its group.
func (f *fixture) wantRule(err error, rule apigen.GroupRule) {
	f.t.Helper()
	if r := rejectionOf(f.t, err); r.Group == nil || r.Group.Rule != rule || r.Group.Group != apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT {
		f.t.Fatalf("refusal = %+v, want the rule %v of the group of reports", r, rule)
	}
}

// wantNoAccess fails the test unless err is an access refusal that names
// the mutation of the write.
func (f *fixture) wantNoAccess(err error, cause error) {
	f.t.Helper()
	if r := rejectionOf(f.t, err); r.Access == nil || len(r.Access.Items) != 1 || !errors.Is(err, cause) {
		f.t.Fatalf("err = %v, want an access refusal that names the mutation for %v", err, cause)
	}
}

func (f *fixture) wantLaws(err error) {
	f.t.Helper()
	if r := rejectionOf(f.t, err); r.Laws == nil {
		f.t.Fatalf("err = %v, want a refusal for a law", err)
	}
}

// issue states a certificate of the hostname of the attempt as the node.
func (f *fixture) issue(id uint64, node string) error {
	chain, key := statetest.Certificate(f.get(id).Hostname, testTime, testTime.Add(90*24*time.Hour))
	return statetest.AcmeCertificate(f.store, f.nodes[node], id, chain, key)
}

// certificate submits the write of the certificate of an attempt as the
// node, as change makes it of the write a node states.
func (f *fixture) certificate(id uint64, node string, change func(secret *apigen.Mutation, attempt *apigen.Mutation)) error {
	chain, key := statetest.Certificate(f.get(id).Hostname, testTime, testTime.Add(90*24*time.Hour))
	mutations := statetest.AcmeCertificateWrite(f.store, id, chain, key)
	change(&mutations[0], &mutations[1])
	ctx := context.Background()
	_, err := f.store.Submit(ctx, state.Operation{Author: apigen.NodeAuthor(f.nodes[node]), Group: certificateGroup, Mutations: mutations}).Wait(ctx)
	return err
}

// wantCertificateRule fails the test unless err is the refusal of a write
// for the rule of the group of the certificate.
func (f *fixture) wantCertificateRule(err error, rule apigen.GroupRule) {
	f.t.Helper()
	if r := rejectionOf(f.t, err); r.Group == nil || r.Group.Rule != rule || r.Group.Group != certificateGroup {
		f.t.Fatalf("refusal = %+v, want the rule %v of the group of the certificate", r, rule)
	}
}

func (f *fixture) wantState(id uint64, want apigen.AcmeIssuanceState) apigen.AcmeIssuanceAttempt {
	f.t.Helper()
	got := f.get(id)
	if got.State != want {
		f.t.Fatalf("attempt %d state = %v, want %v", id, got.State, want)
	}
	return got
}

func wantErr(t *testing.T, got, want error) {
	t.Helper()
	if !errors.Is(got, want) {
		t.Fatalf("error = %v, want %v", got, want)
	}
}

func TestAttemptTakesEachStateInTurn(t *testing.T) {
	f := newFixture(t, "a", "b")
	id := f.create("example.test", 1, "a", "a", "b")
	created := f.wantState(id, stateRequested)
	if created.Challenge.Present || created.Certificate.Present || created.Failure.Present || len(created.ReadyReports) != 0 {
		t.Fatalf("a requested attempt holds reported fields: %+v", created)
	}

	const changesMore = apigen.GroupRule_GROUP_RULE_ACME_REPORT_CHANGES_MORE
	f.wantRule(f.ready(id, "a"), changesMore)
	f.wantNoAccess(f.post(id, "b"), state.ErrNotInitiator)
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	posted := f.wantState(id, stateChallengePosted)
	if posted.Challenge.Value.Token != "tok" || posted.Challenge.Value.KeyAuthorization != "tok.thumb" {
		t.Fatalf("challenge = %+v", posted.Challenge)
	}
	f.wantRule(f.post(id, "a"), changesMore)
	f.wantRule(f.postAnswer(id, "a", "other", "other.thumb"), changesMore)
	if got := f.get(id).Challenge.Value.Token; got != "tok" {
		t.Fatalf("challenge token = %q after a second challenge was refused", got)
	}
	f.wantLaws(f.issue(id, "a"))

	if err := f.ready(id, "a"); err != nil {
		t.Fatal(err)
	}
	if got := f.wantState(id, stateChallengePosted); len(got.ReadyReports) != 1 || got.ReadyReports[0].Node != f.nodes["a"] {
		t.Fatalf("ready reports = %+v", got.ReadyReports)
	}
	f.wantRule(f.ready(id, "a"), changesMore)
	f.wantRule(f.report(id, "a", func(a *apigen.AcmeIssuanceAttempt) {
		a.ReadyReports = append(slices.Clone(a.ReadyReports), apigen.AcmeChallengeReadyReport{Node: f.nodes["b"], Time: testTime})
	}), changesMore)
	f.wantRule(f.report(id, "a", func(a *apigen.AcmeIssuanceAttempt) { a.State = stateChallengeReady }), changesMore)
	if got := f.wantState(id, stateChallengePosted); len(got.ReadyReports) != 1 {
		t.Fatalf("a repeated ready report added an entry: %+v", got.ReadyReports)
	}
	if err := f.ready(id, "b"); err != nil {
		t.Fatal(err)
	}
	if got := f.wantState(id, stateChallengeReady); len(got.ReadyReports) != 2 {
		t.Fatalf("ready reports = %+v", got.ReadyReports)
	}
	f.wantNoAccess(f.ready(id, "b"), state.ErrNotInitiator)

	f.wantNoAccess(f.issue(id, "b"), state.ErrNotInitiator)
	if err := f.issue(id, "a"); err != nil {
		t.Fatal(err)
	}
	issued := f.wantState(id, stateIssued)
	if !issued.Certificate.Present || issued.Certificate.Value.Secret.Version != 1 || issued.Failure.Present {
		t.Fatalf("issued attempt = %+v", issued)
	}

	f.wantLaws(f.post(id, "a"))
	if laws := rejectionOf(t, f.ready(id, "a")).Laws; !breaks(laws, apigen.LawAcmeIssuanceStateTransitions) {
		t.Fatalf("a ready entry on a closed attempt: %+v, want the law of the state transitions", laws)
	}
	f.wantLaws(f.issue(id, "a"))
	f.wantLaws(f.fail(id, "a", "late", f.written(id)))
	f.wantState(id, stateIssued)
	if err := f.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestRequestedAttemptIsIssuedWhenTheCASetsNoChallenge(t *testing.T) {
	f := newFixture(t, "a")
	id := f.create("example.test", 1, "a", "a")
	if err := f.issue(id, "a"); err != nil {
		t.Fatal(err)
	}
	f.wantState(id, stateIssued)
}

func TestCreateRefusals(t *testing.T) {
	f := newFixture(t, "a", "b")
	ctx := context.Background()
	_, err := Create(ctx, f.store, NewAttempt{Hostname: "example.test", Attempt: 1, Method: http01, Initiator: f.nodes["a"], AnsweringNodes: []uint64{f.nodes["b"]}})
	wantErr(t, err, ErrInvalidAttempt)
	_, err = Create(ctx, f.store, NewAttempt{Hostname: "example.test", Attempt: 1, Method: http01, Initiator: f.nodes["a"]})
	wantErr(t, err, ErrInvalidAttempt)
	_, err = Create(ctx, f.store, NewAttempt{Hostname: "example.test", Attempt: 0, Method: http01, Initiator: f.nodes["a"], AnsweringNodes: []uint64{f.nodes["a"]}})
	wantErr(t, err, ErrInvalidAttempt)
	_, err = Create(ctx, f.store, NewAttempt{Hostname: "example.test", Attempt: 1, Initiator: f.nodes["a"], AnsweringNodes: []uint64{f.nodes["a"]}})
	wantErr(t, err, ErrInvalidAttempt)

	f.create("example.test", 1, "a", "a")
	_, err = Create(ctx, f.store, NewAttempt{Hostname: "example.test", Attempt: 2, Method: tlsAlpn01, Initiator: f.nodes["b"], AnsweringNodes: []uint64{f.nodes["b"]}})
	wantErr(t, err, ErrOpenAttempt)
	f.create("other.test", 1, "b", "b")

}

func TestReadyReportFromANodeThatDoesNotAnswer(t *testing.T) {
	f := newFixture(t, "a", "b", "c")
	id := f.create("example.test", 1, "a", "a", "b")
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	f.wantNoAccess(f.ready(id, "c"), state.ErrNoSuchAttempt)
	if got := f.get(id); len(got.ReadyReports) != 0 {
		t.Fatalf("ready reports = %+v", got.ReadyReports)
	}
}

func TestAnsweringNodeThatIsNotConnectedIsNotWaitedFor(t *testing.T) {
	f := newFixture(t, "a", "b")
	f.addNode("c")
	id := f.create("example.test", 1, "a", "a", "b", "c")
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	if err := f.ready(id, "a"); err != nil {
		t.Fatal(err)
	}
	f.wantState(id, stateChallengePosted)
	if err := f.ready(id, "b"); err != nil {
		t.Fatal(err)
	}
	f.wantState(id, stateChallengeReady)
}

func TestDisconnectOfTheLastAwaitedNodeMakesTheAttemptReady(t *testing.T) {
	f := newFixture(t, "a", "b", "c")
	id := f.create("example.test", 1, "a", "a", "b", "c")
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	for _, node := range []string{"a", "b"} {
		if err := f.ready(id, node); err != nil {
			t.Fatal(err)
		}
	}
	f.wantState(id, stateChallengePosted)
	f.connect("c", false)
	if got := f.wantState(id, stateChallengeReady); len(got.ReadyReports) != 2 {
		t.Fatalf("ready reports = %+v", got.ReadyReports)
	}
	if err := f.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestDisconnectOfANodeOthersStillWaitFor(t *testing.T) {
	f := newFixture(t, "a", "b", "c")
	id := f.create("example.test", 1, "a", "a", "b", "c")
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	if err := f.ready(id, "a"); err != nil {
		t.Fatal(err)
	}
	f.connect("c", false)
	f.wantState(id, stateChallengePosted)
}

func TestInitiatorDisconnectFailsItsOpenAttempts(t *testing.T) {
	f := newFixture(t, "a", "b")
	requested := f.create("one.test", 1, "a", "a", "b")
	posted := f.create("two.test", 3, "a", "a", "b")
	other := f.create("three.test", 1, "b", "a", "b")
	if err := f.post(posted, "a"); err != nil {
		t.Fatal(err)
	}
	f.connect("a", false)
	for _, id := range []uint64{requested, posted} {
		got := f.wantState(id, stateFailed)
		if !got.Failure.Present || got.Failure.Value.Reason == "" {
			t.Fatalf("failure = %+v", got.Failure)
		}
	}
	if got := f.get(posted).Failure.Value.RetryAfter.Sub(f.get(requested).Failure.Value.RetryAfter); got != apigen.AcmeRetryDelay(3)-apigen.AcmeRetryDelay(1) {
		t.Fatalf("retry delays differ by %v", got)
	}
	f.wantState(other, stateRequested)
}

func TestEvictionOfTheInitiatorFailsItsOpenAttempts(t *testing.T) {
	f := newFixture(t, "a", "b")
	mine := f.create("one.test", 1, "a", "a", "b")
	other := f.create("two.test", 1, "b", "a", "b")
	if _, err := statetest.EvictNode(f.store, f.store.Self(), f.nodes["a"]); err != nil {
		t.Fatal(err)
	}
	f.wantState(mine, stateFailed)
	f.wantState(other, stateRequested)
	if err := f.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestFailureReports(t *testing.T) {
	f := newFixture(t, "a", "b")
	ctx := context.Background()
	id := f.create("example.test", 2, "a", "a", "b")
	retryAfter := f.written(id).Add(apigen.AcmeRetryDelay(2))
	f.wantNoAccess(f.fail(id, "b", "no", retryAfter), state.ErrNotInitiator)
	latest := f.written(id).Add(apigen.AcmeAttemptDeadline + apigen.AcmeRetryDelay(2))
	f.wantRule(f.fail(id, "a", "no", latest.Add(time.Millisecond)), apigen.GroupRule_GROUP_RULE_ACME_REPORT_RETRY_TOO_LATE)
	f.wantRule(f.report(id, "a", func(a *apigen.AcmeIssuanceAttempt) {
		a.State, a.Failure = stateFailed, apigen.Some(apigen.AcmeIssuanceFailure{Reason: "no", RetryAfter: retryAfter})
		a.Attempt = 1
	}), apigen.GroupRule_GROUP_RULE_ACME_REPORT_CHANGES_MORE)
	f.wantState(id, stateRequested)
	if err := f.fail(id, "a", "the CA refused the order", retryAfter); err != nil {
		t.Fatal(err)
	}
	got := f.wantState(id, stateFailed)
	if got.Failure.Value.Reason != "the CA refused the order" || !got.Failure.Value.RetryAfter.Equal(retryAfter) {
		t.Fatalf("failure = %+v", got.Failure)
	}
	if got.Certificate.Present {
		t.Fatal("a failed attempt holds a certificate")
	}
	_ = ctx
}

// A report is the write of the node, in the group of reports. The primary
// writes the state challenge ready in its own event of the same block, once
// the report completes the set.
func TestAReportIsTheEventOfItsNodeAndThePrimaryWritesReady(t *testing.T) {
	f := newFixture(t, "a", "b")
	id := f.create("example.test", 1, "a", "a", "b")
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	if err := f.ready(id, "a"); err != nil {
		t.Fatal(err)
	}
	blocks, unsubscribe := state.SubscribeBlocks(f.store)
	defer unsubscribe()
	if err := f.ready(id, "b"); err != nil {
		t.Fatal(err)
	}
	block := <-blocks
	var states []apigen.AcmeIssuanceState
	var authors []uint64
	for event := range block.Events() {
		for i := range event.Mutations {
			m := &event.Mutations[i]
			if m.Type() != apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT {
				continue
			}
			if event.Header.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE {
				t.Fatalf("the author of an event is %v, want a node", event.Header.AuthorKind)
			}
			states, authors = append(states, m.Entity().Value.AcmeIssuanceAttempt.State), append(authors, event.Header.Author)
			if node := event.Header.Author == f.nodes["b"]; node != (event.Header.OperationGroupID == apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT) {
				t.Fatalf("the event of author %d states the group %v", event.Header.Author, event.Header.OperationGroupID)
			}
		}
	}
	if !slices.Equal(states, []apigen.AcmeIssuanceState{stateChallengePosted, stateChallengeReady}) || !slices.Equal(authors, []uint64{f.nodes["b"], f.store.Self().ID}) {
		t.Fatalf("the block writes the attempt as %v by %v, want the entry by the node and then the state ready by the primary", states, authors)
	}
	if got := f.row(id); got.Meta.Authorship.Version != 5 || got.Value.State != stateChallengeReady {
		t.Fatalf("the attempt is at version %d in %v, want version 5 and ready", got.Meta.Authorship.Version, got.Value.State)
	}
	if err := f.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

// A node states the version after the one it read. A write at any other is
// stale, and so is a write that the engine refuses for nothing else.
func TestAReportAtAnotherVersionIsStale(t *testing.T) {
	f := newFixture(t, "a", "b")
	ctx := context.Background()
	id := f.create("example.test", 1, "a", "a", "b")
	read := f.row(id)
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	submit := func(node string, version uint32, attempt apigen.AcmeIssuanceAttempt) error {
		_, err := f.store.Submit(ctx, state.Operation{
			Author: apigen.NodeAuthor(f.nodes[node]), Group: apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT,
			Mutations: []apigen.Mutation{apigen.AcmeIssuanceAttemptUpdateOf(version, attempt)},
		}).Wait(ctx)
		return err
	}
	late := acmeattempts.Failed(read.Value, "no", f.written(id))
	if err := submit("a", read.Meta.Authorship.Version+1, late); !errors.Is(err, state.ErrVersion) || rejectionOf(t, err).Stale == nil {
		t.Fatalf("a failure stated on the attempt as it was before the challenge: err = %v, want a stale write", err)
	}
	f.wantState(id, stateChallengePosted)

	gone := late
	gone.ID = 999
	f.wantNoAccess(submit("a", 2, gone), state.ErrNoSuchAttempt)

	user := state.Operation{Author: apigen.Author{Kind: apigen.AuthorKind_AUTHOR_KIND_USER, ID: 1}, Group: apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT,
		Mutations: []apigen.Mutation{apigen.AcmeIssuanceAttemptUpdateOf(read.Meta.Authorship.Version+2, acmeattempts.Failed(f.get(id), "no", f.written(id)))}}
	_, err := f.store.Submit(ctx, user).Wait(ctx)
	if r := rejectionOf(t, err); r.Access == nil || len(r.Access.Items) != 0 {
		t.Fatalf("a user states a report: %+v, want an access refusal with no item", r)
	}

	empty := acmeattempts.Failed(f.get(id), "no", f.written(id))
	empty.Challenge.Value.Token = ""
	if laws := rejectionOf(t, submit("a", read.Meta.Authorship.Version+2, empty)).Laws; !breaks(laws, apigen.LawNonEmptyStringNotEmpty) {
		t.Fatalf("a report that states a challenge with no token: %+v, want the law of the scalar", laws)
	}
	create := apigen.AcmeIssuanceAttemptUpdateOf(read.Meta.Authorship.Version+2, late)
	create.Header.Kind = apigen.MutationKind_MUTATION_KIND_CREATE
	_, err = f.store.Submit(ctx, state.Operation{Author: apigen.NodeAuthor(f.nodes["a"]), Group: apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT, Mutations: []apigen.Mutation{create}}).Wait(ctx)
	f.wantRule(err, apigen.GroupRule_GROUP_RULE_ACME_REPORT_SHAPE)
	f.wantState(id, stateChallengePosted)
}

func (f *fixture) row(id uint64) *pq.AcmeIssuanceAttemptEvent {
	f.t.Helper()
	row, err := f.store.Queries().GetAcmeIssuanceAttempt(context.Background(), id)
	if err != nil {
		f.t.Fatalf("reading attempt %d: %v", id, err)
	}
	return row
}

// breaks reports whether the one violation of a write of one mutation is of
// the law.
func breaks(v *apigen.LawViolations, law apigen.Law) bool {
	if v == nil || len(v.Mutations) != 1 || len(v.Mutations[0].Violations) != 1 {
		return false
	}
	return reflect.DeepEqual(v.Mutations[0].Violations[0].Law, law.Identity())
}

// rejectionOf is the refusal of a write as it is answered.
func rejectionOf(t *testing.T, err error) apigen.OperationRejectionValueOneof {
	t.Helper()
	var refused *state.OperationError
	if !errors.As(err, &refused) {
		t.Fatalf("err = %v, want the refusal of an operation", err)
	}
	rejection, ok := refused.Rejection()
	if !ok {
		t.Fatalf("the refusal %v has no class", err)
	}
	return rejection.Rejection.Value
}

// The primary fails an attempt as a write of a group of its own. The write
// states the attempt as the primary read it, so an attempt that a node wrote
// since then refuses it as stale, and the attempt is as the node left it.
func TestThePrimaryFailsAnAttemptAsAWriteThatIsStaleOnceTheAttemptChanged(t *testing.T) {
	f := newFixture(t, "a", "b")
	ctx := context.Background()
	id := f.create("example.test", 1, "a", "a", "b")
	blocks, unsubscribe := state.SubscribeBlocks(f.store)
	defer unsubscribe()

	read := f.row(id)
	if err := f.postAnswer(id, "a", "t", "k"); err != nil {
		t.Fatal(err)
	}
	<-blocks
	err := Fail(ctx, f.store, read, "the attempt passed its deadline", testTime)
	if !errors.Is(err, state.ErrVersion) || rejectionOf(t, err).Stale == nil {
		t.Fatalf("failing an attempt that was written since it was read: err = %v, want a stale write", err)
	}
	f.wantState(id, stateChallengePosted)

	if err := Fail(ctx, f.store, f.row(id), "the attempt passed its deadline", testTime); err != nil {
		t.Fatal(err)
	}
	got := f.wantState(id, stateFailed)
	if got.Failure.Value.Reason != "the attempt passed its deadline" || !got.Failure.Value.RetryAfter.Equal(testTime) || got.Challenge.Value.Token != "t" {
		t.Fatalf("the failed attempt = %+v, want the attempt as it was with its failure", got)
	}
	block := <-blocks
	var stated bool
	for event := range block.Events() {
		if h := event.Header; h.OperationGroupID == apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_FAILURE {
			stated = h.AuthorKind == apigen.AuthorKind_AUTHOR_KIND_NODE && h.Author == f.store.Self().ID
		}
	}
	if !stated {
		t.Fatal("no event of the block holds the group of the failure with the primary's node as its author")
	}

	// A closed attempt takes no failure, whatever version the write states.
	err = Fail(ctx, f.store, f.row(id), "again", testTime.Add(time.Hour))
	if laws := rejectionOf(t, err).Laws; !breaks(laws, apigen.LawAcmeIssuanceStateTransitions) {
		t.Fatalf("failing a closed attempt: err = %v, want the law of the state transitions", err)
	}
	if got := f.get(id); got.Failure.Value.Reason != "the attempt passed its deadline" {
		t.Fatalf("a closed attempt was failed again: %+v", got.Failure)
	}
}

func TestTheFailureOfAnAttemptIsRefusedOutsideItsGroup(t *testing.T) {
	f := newFixture(t, "a", "b")
	ctx := context.Background()
	id := f.create("example.test", 1, "a", "a", "b")
	other := f.create("other.test", 1, "b", "b")
	const group = apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_FAILURE
	failure := func(id uint64, change func(*apigen.AcmeIssuanceAttempt)) apigen.Mutation {
		row := f.row(id)
		attempt := acmeattempts.Failed(row.Value, "no", testTime)
		if change != nil {
			change(&attempt)
		}
		m := pq.AcmeIssuanceAttemptMutation(pq.Update, id, attempt)
		m.Version = row.Meta.Authorship.Version + 1
		return m.Wire()
	}
	submit := func(author apigen.Author, mutations ...apigen.Mutation) apigen.OperationRejectionValueOneof {
		t.Helper()
		_, err := f.store.Submit(ctx, state.Operation{Author: author, Group: group, Mutations: mutations}).Wait(ctx)
		return rejectionOf(t, err)
	}
	self := f.store.Self()
	rule := func(r apigen.OperationRejectionValueOneof) apigen.GroupRule {
		if r.Group == nil {
			return 0
		}
		return r.Group.Rule
	}

	if r := submit(apigen.NodeAuthor(f.nodes["a"]), failure(id, nil)); r.Access == nil || len(r.Access.Items) != 0 {
		t.Fatalf("the initiator states the failure in the group of the primary: %+v, want an access refusal with no item", r)
	}
	if r := submit(self, failure(id, nil), failure(other, nil)); rule(r) != apigen.GroupRule_GROUP_RULE_ACME_FAILURE_SHAPE {
		t.Fatalf("two failures in one write: %+v", r)
	}
	if r := submit(self, failure(id, func(a *apigen.AcmeIssuanceAttempt) {
		a.State, a.Failure = stateChallengePosted, apigen.Maybe[apigen.AcmeIssuanceFailure]{}
		a.Challenge = apigen.Some(apigen.AcmeChallengeAnswer{Token: "t", KeyAuthorization: "k"})
	})); rule(r) != apigen.GroupRule_GROUP_RULE_ACME_FAILURE_SHAPE {
		t.Fatalf("an update to another state: %+v", r)
	}
	if r := submit(self, failure(id, func(a *apigen.AcmeIssuanceAttempt) { a.Failure = apigen.Maybe[apigen.AcmeIssuanceFailure]{} })); !breaks(r.Laws, apigen.LawAcmeIssuanceAttemptFailureWhenFailed) {
		t.Fatalf("a failed attempt with no failure: %+v", r)
	}
	if r := submit(self, failure(id, func(a *apigen.AcmeIssuanceAttempt) { a.Initiator = f.nodes["b"] })); rule(r) != apigen.GroupRule_GROUP_RULE_ACME_FAILURE_CHANGES_MORE {
		t.Fatalf("a failure that names another initiator: %+v", r)
	}
	gone := failure(id, nil)
	gone.Header.EntityID = 999
	gone.Entity().Value.AcmeIssuanceAttempt.ID = 999
	if r := submit(self, gone); r.Access == nil || len(r.Access.Items) != 1 {
		t.Fatalf("the failure of an attempt that does not exist: %+v, want an access refusal that names the mutation", r)
	}
	f.wantState(id, stateRequested)
	f.wantState(other, stateRequested)
}

func TestRetentionKeepsTheLastIssuedAndTheLastAttempt(t *testing.T) {
	f := newFixture(t, "a")
	ctx := context.Background()
	first := f.create("example.test", 1, "a", "a")
	if err := f.issue(first, "a"); err != nil {
		t.Fatal(err)
	}
	second := f.create("example.test", 1, "a", "a")
	if err := statetest.FailAcmeAttempt(f.store, second, "no"); err != nil {
		t.Fatal(err)
	}
	third := f.create("example.test", 2, "a", "a")
	if got := f.ids("example.test"); len(got) != 2 || got[0] != first || got[1] != third {
		t.Fatalf("attempts = %v, want [%d %d]", got, first, third)
	}
	if err := f.issue(third, "a"); err != nil {
		t.Fatal(err)
	}
	if got := f.ids("example.test"); len(got) != 1 || got[0] != third {
		t.Fatalf("attempts = %v, want [%d]", got, third)
	}
	if err := f.store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestRetryDelay(t *testing.T) {
	want := []time.Duration{time.Minute, time.Minute, 5 * time.Minute, 30 * time.Minute, 2 * time.Hour, 6 * time.Hour, 24 * time.Hour, 24 * time.Hour}
	for attempt, delay := range want {
		if got := apigen.AcmeRetryDelay(uint32(attempt)); got != delay {
			t.Fatalf("apigen.AcmeRetryDelay(%d) = %v, want %v", attempt, got, delay)
		}
	}
}

// The initiator states the certificate of an attempt as one write: the
// internal secret of the hostname with the value it states, and the attempt
// as issued. The engine seals the value, so the secret it writes holds the
// sealed value alone. The first certificate of a hostname creates the secret
// and names it by a placeholder, and a later one gives the secret its next
// version. The primary deletes the attempts the certificate makes old in an
// event of its own.
func TestTheCertificateOfAnAttemptIsOneWriteOfItsInitiator(t *testing.T) {
	f := newFixture(t, "a", "b")
	ctx := context.Background()
	q := f.store.Queries()
	first := f.create("example.test", 1, "a", "a", "b")

	const shape, changesMore, invalid = apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_SHAPE, apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_CHANGES_MORE, apigen.GroupRule_GROUP_RULE_ACME_CERTIFICATE_INVALID
	chain, key := statetest.Certificate("example.test", testTime, testTime.Add(90*24*time.Hour))
	alone := statetest.AcmeCertificateWrite(f.store, first, chain, key)[1:]
	_, err := f.store.Submit(ctx, state.Operation{Author: apigen.NodeAuthor(f.nodes["a"]), Group: certificateGroup, Mutations: alone}).Wait(ctx)
	f.wantCertificateRule(err, shape)
	f.wantCertificateRule(f.certificate(first, "a", func(secret, _ *apigen.Mutation) { secret.Entity().Value.Secret.Value = nil }), shape)
	f.wantCertificateRule(f.certificate(first, "a", func(secret, _ *apigen.Mutation) {
		secret.Entity().Value.Secret.Sealed = apigen.Some(apigen.SealedSecret{SmkVersion: 1, Ciphertext: []byte{1}, Nonce: []byte{1}})
	}), shape)
	f.wantCertificateRule(f.certificate(first, "a", func(secret, _ *apigen.Mutation) { secret.Entity().Value.Secret.Fs.Key = "internal.other" }), changesMore)
	f.wantCertificateRule(f.certificate(first, "a", func(secret, _ *apigen.Mutation) { secret.Entity().Value.Secret.SpaceID = 1 }), changesMore)
	f.wantCertificateRule(f.certificate(first, "a", func(_, attempt *apigen.Mutation) {
		attempt.Entity().Value.AcmeIssuanceAttempt.AnsweringNodes = []uint64{f.nodes["a"]}
	}), changesMore)
	f.wantCertificateRule(f.certificate(first, "a", func(_, attempt *apigen.Mutation) {
		attempt.Entity().Value.AcmeIssuanceAttempt.Certificate.Value.Secret.SecretID = 77
	}), changesMore)
	other, otherKey := statetest.Certificate("other.test", testTime, testTime.Add(time.Hour))
	f.wantCertificateRule(f.certificate(first, "a", func(secret, _ *apigen.Mutation) {
		secret.Entity().Value.Secret.Value = slices.Concat(other, []byte("\n"), otherKey)
	}), invalid)
	f.wantCertificateRule(f.certificate(first, "a", func(secret, _ *apigen.Mutation) {
		secret.Entity().Value.Secret.Value = slices.Concat(chain, []byte("\n"), otherKey)
	}), invalid)
	f.wantCertificateRule(f.certificate(first, "a", func(_, attempt *apigen.Mutation) {
		attempt.Entity().Value.AcmeIssuanceAttempt.Certificate.Value.NotAfter = testTime.Add(time.Hour)
	}), invalid)
	if r := rejectionOf(t, f.certificate(first, "a", func(_, attempt *apigen.Mutation) { attempt.Header.Version++ })); r.Stale == nil {
		t.Fatalf("a certificate at another version of the attempt: %+v, want a stale write", r)
	}
	f.wantNoAccess(f.issue(first, "b"), state.ErrNotInitiator)
	f.wantState(first, stateRequested)

	blocks, unsubscribe := state.SubscribeBlocks(f.store)
	defer unsubscribe()
	if err := f.issue(first, "a"); err != nil {
		t.Fatal(err)
	}
	ref := f.wantState(first, stateIssued).Certificate.Value.Secret
	stored, err := q.GetSecretVersionJoined(ctx, ref.Ref())
	if err != nil || ref.Version != 1 || stored.Secret.SpaceID != 0 || stored.Secret.Key != "internal.acme.cert.example.test" {
		t.Fatalf("the certificate names %+v, which is %+v, %v: want version 1 of the internal secret of the hostname", ref, stored.Secret, err)
	}
	if !bytes.Contains(stored.Version.Ciphertext, []byte("BEGIN CERTIFICATE")) {
		t.Fatal("the secret does not hold the value the seal of the engine made")
	}
	block := <-blocks
	var written []string
	for event := range block.Events() {
		if event.Header.Author != f.nodes["a"] || event.Header.OperationGroupID != certificateGroup {
			t.Fatalf("the event of the first certificate is of author %d and group %v", event.Header.Author, event.Header.OperationGroupID)
		}
		for i := range event.Mutations {
			m := &event.Mutations[i]
			written = append(written, fmt.Sprint(m.Type(), m.Kind()))
			if secret := m.Entity().Value.Secret; secret != nil && (len(secret.Value) != 0 || !secret.Sealed.Present || secret.ID != ref.SecretID) {
				t.Fatalf("the secret of the log holds a stated value, no sealed value or another id: %d", secret.ID)
			}
		}
	}
	if want := []string{fmt.Sprint(apigen.CoreEntityType_CORE_ENTITY_SECRET, pq.Create), fmt.Sprint(apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, pq.Update)}; !slices.Equal(written, want) {
		t.Fatalf("the block of the first certificate writes %v, want %v", written, want)
	}

	second := f.create("example.test", 1, "a", "a", "b")
	if r := rejectionOf(t, f.certificate(second, "a", func(secret, attempt *apigen.Mutation) {
		secret.Header.Version++
		attempt.Entity().Value.AcmeIssuanceAttempt.Certificate.Value.Secret.Version++
	})); r.Stale == nil {
		t.Fatalf("a certificate at another version of the secret: %+v, want a stale write", r)
	}
	f.wantCertificateRule(f.certificate(second, "a", func(secret, attempt *apigen.Mutation) {
		created := apigen.SecretValueMutationOf(pq.Create, 1, apigen.Secret{Fs: secret.Entity().Value.Secret.Fs, Value: secret.Entity().Value.Secret.Value})
		*secret = created
		attempt.Entity().Value.AcmeIssuanceAttempt.Certificate.Value.Secret = apigen.SecretRef{SecretID: apigen.PlaceholderID(0), Version: 1}
	}), changesMore)
	if err := f.issue(second, "a"); err != nil {
		t.Fatal(err)
	}
	renewed := f.wantState(second, stateIssued).Certificate.Value.Secret
	if renewed.SecretID != ref.SecretID || renewed.Version != 2 {
		t.Fatalf("the certificate of the renewal names %+v, want version 2 of secret %d", renewed, ref.SecretID)
	}
	block = <-blocks
	block = <-blocks
	var deleted []uint64
	for event := range block.Events() {
		for i := range event.Mutations {
			if m := &event.Mutations[i]; m.Kind() == pq.Delete {
				if event.Header.Author != f.store.Self().ID || m.Type() != apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT {
					t.Fatalf("author %d deletes a %v", event.Header.Author, m.Type())
				}
				deleted = append(deleted, m.EntityID())
			}
		}
	}
	if !slices.Equal(deleted, []uint64{first}) || !slices.Equal(f.ids("example.test"), []uint64{second}) {
		t.Fatalf("the block of the renewal deletes the attempts %v and leaves %v, want the first deleted by the primary", deleted, f.ids("example.test"))
	}

	f.store.SetSecretSealer(func(uint64, []byte) (apigen.SealedSecret, bool) { return apigen.SealedSecret{}, false })
	third := f.create("example.test", 1, "a", "a", "b")
	f.wantCertificateRule(f.issue(third, "a"), apigen.GroupRule_GROUP_RULE_SECRETS_LOCKED)
	f.wantState(third, stateRequested)
	if err := f.store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}
