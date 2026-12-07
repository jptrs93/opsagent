package state_test

import (
	"context"
	"net/netip"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const reportGroup = apigen.OperationGroup_OPERATION_GROUP_NODE_REPORT

func reportStore(t *testing.T) (*state.Engine, uint64) {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	statetest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	worker := statetest.EnsureNode(store, "worker", "worker", netip.MustParseAddr("10.0.0.2"), statetest.WGKeyOf("worker"))
	return store, worker
}

func addr(s string) apigen.IpAddress { return apigen.AddrOf(netip.MustParseAddr(s)) }

func wantReportRule(t *testing.T, err error, rule apigen.GroupRule) {
	t.Helper()
	got := rejectionOf(t, err)
	if got.Group == nil || got.Group.Group != reportGroup || got.Group.Rule != rule {
		t.Fatalf("refusal = %+v (%v), want the rule %v of the group", got, err, rule)
	}
}

func nodeLeaf(t *testing.T, store *state.Engine, id uint64) *apigen.NodeEntityLeaf {
	t.Helper()
	held, err := projection.NodeOf(store.Projection().Tree(), id)
	if err != nil || held == nil {
		t.Fatalf("the projection holds no entity of node %d: %v", id, err)
	}
	return held
}

func TestAReportWritesWhatTheNodeReadsOfItselfAndItsProjectionHoldsTheVersion(t *testing.T) {
	store, worker := reportStore(t)
	before := nodeLeaf(t, store, worker)
	receipt, err := statetest.ReportNode(store, worker, func(r *apigen.NodeReported) {
		r.UnderlayAddress = addr("10.0.0.20")
		r.WgPublicKey = statetest.WGKeyOf("worker again")
		r.HostAddresses = []apigen.IpAddress{addr("192.0.2.3"), addr("192.0.2.7")}
	})
	if err != nil {
		t.Fatal(err)
	}
	a := receipt.Applied[0].Metadata.Authorship
	if a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.Author != worker || a.Version != before.Version+1 {
		t.Fatalf("the report is authored by %v %d at version %d, want the node at version %d", a.AuthorKind, a.Author, a.Version, before.Version+1)
	}
	held := nodeLeaf(t, store, worker)
	if held.Version != a.Version || held.Node.Reported.UnderlayAddress.Addr() != netip.MustParseAddr("10.0.0.20") ||
		held.Node.Reported.WgPublicKey != statetest.WGKeyOf("worker again") || len(held.Node.Reported.HostAddresses) != 2 {
		t.Fatalf("the projection holds %+v at version %d", held.Node.Reported, held.Version)
	}
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}

	_, err = statetest.ReportNode(store, worker, func(*apigen.NodeReported) {})
	wantReportRule(t, err, apigen.GroupRule_GROUP_RULE_UNCHANGED)
}

func TestAReportOfAnEarlierVersionIsStale(t *testing.T) {
	store, worker := reportStore(t)
	stale := statetest.NodeReport(store, worker, func(r *apigen.NodeReported) { r.HostAddresses = []apigen.IpAddress{addr("192.0.2.3")} })
	if _, err := statetest.ReportNode(store, worker, func(r *apigen.NodeReported) { r.HostAddresses = []apigen.IpAddress{addr("192.0.2.7")} }); err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	_, err := store.Submit(ctx, state.Operation{Author: apigen.NodeAuthor(worker), Group: reportGroup, Mutations: []apigen.Mutation{stale}}).Wait(ctx)
	if got := rejectionOf(t, err); got.Stale == nil {
		t.Fatalf("refusal = %+v (%v), want a stale refusal", got, err)
	}
}

func TestAReportChangesWhatTheNodeReadsOfItselfAlone(t *testing.T) {
	store, worker := reportStore(t)
	ctx := context.Background()
	for name, change := range map[string]func(*apigen.Node){
		"its name":       func(n *apigen.Node) { n.Operator.Name = "renamed" },
		"its status":     func(n *apigen.Node) { n.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING },
		"its identifier": func(n *apigen.Node) { n.Reported.Identifier = "other" },
	} {
		m := statetest.NodeUpdate(store, worker, func(n *apigen.Node) {
			change(n)
			n.Reported.HostAddresses = []apigen.IpAddress{addr("192.0.2.3")}
		})
		_, err := store.Submit(ctx, state.Operation{Author: apigen.NodeAuthor(worker), Group: reportGroup,
			Mutations: []apigen.Mutation{apigen.NodeReportMutationOf(m.Header.Version, *m.Entity().Value.Node)}}).Wait(ctx)
		if err == nil {
			t.Fatalf("a report changed %s", name)
		}
		wantReportRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_REPORT_CHANGES_MORE)
	}
}

func TestAReportIsInItsNormalForm(t *testing.T) {
	store, worker := reportStore(t)
	mapped := netip.MustParseAddr("::ffff:10.0.0.20").As16()
	for name, change := range map[string]func(*apigen.NodeReported){
		"a key that is no key": func(r *apigen.NodeReported) { r.WgPublicKey = "not a key" },
		"host addresses unsorted": func(r *apigen.NodeReported) {
			r.HostAddresses = []apigen.IpAddress{addr("192.0.2.7"), addr("192.0.2.3")}
		},
		"a host address twice": func(r *apigen.NodeReported) {
			r.HostAddresses = []apigen.IpAddress{addr("192.0.2.3"), addr("192.0.2.3")}
		},
		"a mapped underlay address": func(r *apigen.NodeReported) {
			r.UnderlayAddress = apigen.IpAddress{Value: apigen.IpAddressValueOneof{Ipv6: &apigen.IPv6Address{Octets: mapped[:]}}}
		},
	} {
		_, err := statetest.ReportNode(store, worker, change)
		if err == nil {
			t.Fatalf("a report with %s was written", name)
		}
		wantReportRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_REPORT_FORM)
	}
}

func TestAReportKeepsTheAddressFamilyOfTheOtherMembers(t *testing.T) {
	store, worker := reportStore(t)
	_, err := statetest.ReportNode(store, worker, func(r *apigen.NodeReported) { r.UnderlayAddress = addr("2001:db8::2") })
	wantReportRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_REPORT_UNDERLAY_FAMILY)
}

func TestANodeReportsItselfAlone(t *testing.T) {
	store, worker := reportStore(t)
	ctx := context.Background()
	report := func() apigen.Mutation {
		return statetest.NodeReport(store, worker, func(r *apigen.NodeReported) { r.HostAddresses = []apigen.IpAddress{addr("192.0.2.3")} })
	}
	for name, author := range map[string]apigen.Author{
		"another node": store.Self(),
		"a user":       apigen.UserAuthor(1),
	} {
		_, err := store.Submit(ctx, state.Operation{Author: author, Group: reportGroup, Mutations: []apigen.Mutation{report()}}).Wait(ctx)
		if err == nil {
			t.Fatalf("%s reported the node", name)
		}
		if got := rejectionOf(t, err); got.Access == nil {
			t.Fatalf("%s: refusal = %+v (%v), want an access refusal", name, got, err)
		}
	}

	pending, _, err := statetest.RequestEnrollment(store, enrollmentReported("machine-a", "10.0.0.9"))
	if err != nil {
		t.Fatal(err)
	}
	_, err = statetest.ReportNode(store, pending, func(r *apigen.NodeReported) { r.HostAddresses = nil })
	if got := rejectionOf(t, err); got.Access == nil {
		t.Fatalf("refusal of a report of a request for enrolment = %+v (%v), want an access refusal", got, err)
	}

	update := report()
	for name, ms := range map[string][]apigen.Mutation{
		"two updates": {report(), report()},
		"a create":    {apigen.NodeEnrollmentMutationOf(*update.Entity().Value.Node)},
	} {
		_, err := store.Submit(ctx, state.Operation{Author: apigen.NodeAuthor(worker), Group: reportGroup, Mutations: ms}).Wait(ctx)
		if err == nil {
			t.Fatalf("a report of %s was written", name)
		}
		wantReportRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_REPORT_SHAPE)
	}
}
