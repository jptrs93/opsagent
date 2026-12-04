package acmeissue

import (
	"context"
	"errors"
	"net/netip"
	"path/filepath"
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

type fixture struct {
	t     *testing.T
	store *state.Engine
	nodes map[string]uint64
}

func newFixture(t *testing.T, names ...string) *fixture {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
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
	nodes.SetNodeStatusByIdentifier(f.store, name, connected, testTime)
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

func (f *fixture) post(id uint64, node string) error {
	return PostChallenge(context.Background(), f.store, f.nodes[node], id, apigen.AcmeChallengeAnswer{Token: "tok", KeyAuthorization: "tok.thumb"})
}

func (f *fixture) ready(id uint64, node string) error {
	return ReportReady(context.Background(), f.store, testTime.Add(time.Second), f.nodes[node], id)
}

func (f *fixture) issue(id uint64, node string) error {
	ctx := context.Background()
	return state.Write(f.store, f.store.Self(), func(q *pq.Queries, b *state.Block) error {
		reg, err := CheckRegistration(ctx, q, f.nodes[node], id)
		if err != nil {
			return err
		}
		reg.Apply(ctx, b, apigen.AcmeIssuedCertificate{Secret: apigen.SecretRef{SecretID: 9, Version: 1}, NotBefore: testTime, NotAfter: testTime.Add(90 * 24 * time.Hour)})
		return nil
	})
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

	wantErr(t, f.ready(id, "a"), ErrWrongState)
	wantErr(t, f.post(id, "b"), ErrNotInitiator)
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	posted := f.wantState(id, stateChallengePosted)
	if posted.Challenge.Value.Token != "tok" || posted.Challenge.Value.KeyAuthorization != "tok.thumb" {
		t.Fatalf("challenge = %+v", posted.Challenge)
	}
	if err := f.post(id, "a"); err != nil {
		t.Fatalf("a repeated challenge report: %v", err)
	}
	wantErr(t, PostChallenge(context.Background(), f.store, f.nodes["a"], id, apigen.AcmeChallengeAnswer{Token: "other", KeyAuthorization: "other.thumb"}), ErrWrongState)
	wantErr(t, f.issue(id, "a"), ErrWrongState)

	if err := f.ready(id, "a"); err != nil {
		t.Fatal(err)
	}
	if got := f.wantState(id, stateChallengePosted); len(got.ReadyReports) != 1 || got.ReadyReports[0].Node != f.nodes["a"] {
		t.Fatalf("ready reports = %+v", got.ReadyReports)
	}
	if err := f.ready(id, "a"); err != nil {
		t.Fatalf("a repeated ready report: %v", err)
	}
	if got := f.wantState(id, stateChallengePosted); len(got.ReadyReports) != 1 {
		t.Fatalf("a repeated ready report added an entry: %+v", got.ReadyReports)
	}
	if err := f.ready(id, "b"); err != nil {
		t.Fatal(err)
	}
	if got := f.wantState(id, stateChallengeReady); len(got.ReadyReports) != 2 {
		t.Fatalf("ready reports = %+v", got.ReadyReports)
	}
	if err := f.ready(id, "b"); err != nil {
		t.Fatalf("a ready report for a ready attempt: %v", err)
	}

	wantErr(t, f.issue(id, "b"), ErrNotInitiator)
	if err := f.issue(id, "a"); err != nil {
		t.Fatal(err)
	}
	issued := f.wantState(id, stateIssued)
	if !issued.Certificate.Present || issued.Certificate.Value.Secret.SecretID != 9 || issued.Failure.Present {
		t.Fatalf("issued attempt = %+v", issued)
	}

	wantErr(t, f.post(id, "a"), ErrAttemptClosed)
	wantErr(t, f.ready(id, "a"), ErrAttemptClosed)
	wantErr(t, f.issue(id, "a"), ErrAttemptClosed)
	wantErr(t, ReportFailure(context.Background(), f.store, testTime, f.nodes["a"], id, "late"), ErrAttemptClosed)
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

	wantErr(t, f.post(999, "a"), ErrAttemptNotFound)
	wantErr(t, f.ready(999, "a"), ErrAttemptNotFound)
}

func TestReadyReportFromANodeThatDoesNotAnswer(t *testing.T) {
	f := newFixture(t, "a", "b", "c")
	id := f.create("example.test", 1, "a", "a", "b")
	if err := f.post(id, "a"); err != nil {
		t.Fatal(err)
	}
	wantErr(t, f.ready(id, "c"), ErrNotAnswering)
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
	if got := f.get(posted).Failure.Value.RetryAfter.Sub(f.get(requested).Failure.Value.RetryAfter); got != acmeattempts.RetryDelay(3)-acmeattempts.RetryDelay(1) {
		t.Fatalf("retry delays differ by %v", got)
	}
	f.wantState(other, stateRequested)
}

func TestEvictionOfTheInitiatorFailsItsOpenAttempts(t *testing.T) {
	f := newFixture(t, "a", "b")
	mine := f.create("one.test", 1, "a", "a", "b")
	other := f.create("two.test", 1, "b", "a", "b")
	if _, err := nodes.EvictNode(apigen.Context{Ctx: context.Background()}, f.store, "a", 0, true); err != nil {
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
	wantErr(t, ReportFailure(ctx, f.store, testTime, f.nodes["b"], id, "no"), ErrNotInitiator)
	if err := ReportFailure(ctx, f.store, testTime, f.nodes["a"], id, "the CA refused the order"); err != nil {
		t.Fatal(err)
	}
	got := f.wantState(id, stateFailed)
	if got.Failure.Value.Reason != "the CA refused the order" || !got.Failure.Value.RetryAfter.Equal(testTime.Add(5*time.Minute)) {
		t.Fatalf("failure = %+v", got.Failure)
	}
	if got.Certificate.Present {
		t.Fatal("a failed attempt holds a certificate")
	}

	next := f.create("example.test", 3, "b", "a", "b")
	if err := Fail(ctx, f.store, next, "the routes state another method", testTime); err != nil {
		t.Fatal(err)
	}
	if got := f.wantState(next, stateFailed); !got.Failure.Value.RetryAfter.Equal(testTime) {
		t.Fatalf("retry after = %v", got.Failure.Value.RetryAfter)
	}
	if err := Fail(ctx, f.store, next, "again", testTime.Add(time.Hour)); err != nil {
		t.Fatal(err)
	}
	if got := f.get(next); got.Failure.Value.Reason != "the routes state another method" {
		t.Fatalf("a closed attempt was failed again: %+v", got.Failure)
	}
}

func TestRetentionKeepsTheLastIssuedAndTheLastAttempt(t *testing.T) {
	f := newFixture(t, "a")
	ctx := context.Background()
	first := f.create("example.test", 1, "a", "a")
	if err := f.issue(first, "a"); err != nil {
		t.Fatal(err)
	}
	second := f.create("example.test", 1, "a", "a")
	if err := ReportFailure(ctx, f.store, testTime, f.nodes["a"], second, "no"); err != nil {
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

	other := f.create("other.test", 1, "a", "a")
	if err := state.Write(f.store, f.store.Self(), func(q *pq.Queries, b *state.Block) error {
		DeleteHostname(ctx, q, b, "example.test")
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if got := f.ids("example.test"); len(got) != 0 {
		t.Fatalf("attempts = %v after the hostname was deleted", got)
	}
	f.wantState(other, stateRequested)
	if err := f.store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestRetryDelay(t *testing.T) {
	want := []time.Duration{time.Minute, time.Minute, 5 * time.Minute, 30 * time.Minute, 2 * time.Hour, 6 * time.Hour, 24 * time.Hour, 24 * time.Hour}
	for attempt, delay := range want {
		if got := acmeattempts.RetryDelay(uint32(attempt)); got != delay {
			t.Fatalf("acmeattempts.RetryDelay(%d) = %v, want %v", attempt, got, delay)
		}
	}
}
