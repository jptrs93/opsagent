package state_test

import (
	"bytes"
	"context"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const nodeStatusGroup = apigen.OperationGroup_OPERATION_GROUP_NODE_STATUS

func wantNodeStatusRule(t *testing.T, err error, rule apigen.GroupRule) {
	t.Helper()
	got := rejectionOf(t, err)
	if got.Group == nil || got.Group.Group != nodeStatusGroup || got.Group.Rule != rule {
		t.Fatalf("refusal = %+v (%v), want the rule %v of the group", got, err, rule)
	}
}

func proxyFailure(reason string) apigen.ReconcileFailure {
	return apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: reason}
}

func TestANodeStatesTheStatusOfItsReconciliationAsVersionsInTheReportedStream(t *testing.T) {
	store, worker := reportStore(t)
	ctx := context.Background()
	before := nodeLeaf(t, store, worker)
	first := apigen.NodeReportedStatus{NodeVersion: before.Version, RuntimeVersions: "containerd 2.0.4",
		Profile: apigen.Some(apigen.AppliedProfile{ProfileID: 4, Version: 2, SshMissingAccounts: []string{"ann", "zed"}}),
		Proxy:   apigen.Some(apigen.ProxyStatus{Version: "v1.0.0", Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})})}
	receipt, err := statetest.StateNodeStatus(store, worker, 1, first)
	if err != nil {
		t.Fatal(err)
	}
	a := receipt.Applied[0].Metadata.Authorship
	if a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.Author != worker || a.Version != 1 || pq.StreamOf(receipt.Applied[0].Mutation.Type()) != pq.StreamReported {
		t.Fatalf("the status is authored by %v %d at version %d in the stream %v, want the node at version 1 in the reported stream", a.AuthorKind, a.Author, a.Version, pq.StreamOf(receipt.Applied[0].Mutation.Type()))
	}
	if after := nodeLeaf(t, store, worker); after.Version != before.Version {
		t.Fatalf("a status of the node wrote the node: version %d, want %d", after.Version, before.Version)
	}
	first.NodeID = worker
	held, err := store.Queries().LatestNodeReportedStatus(ctx, worker)
	if err != nil || held == nil || !bytes.Equal(held.Encode(), first.Encode()) {
		t.Fatalf("the table holds %+v, %v, want the status the node stated", held, err)
	}

	_, err = statetest.StateNodeStatus(store, worker, 2, first)
	wantNodeStatusRule(t, err, apigen.GroupRule_GROUP_RULE_UNCHANGED)

	second := first
	second.Failures = []apigen.ReconcileFailure{proxyFailure("the proxy crashed")}
	for _, version := range []uint32{1, 3} {
		_, err = statetest.StateNodeStatus(store, worker, version, second)
		if got := rejectionOf(t, err); got.Stale == nil {
			t.Fatalf("version %d after version 1: refusal = %+v (%v), want a stale refusal", version, got, err)
		}
	}
	if _, err := statetest.StateNodeStatus(store, worker, 2, second); err != nil {
		t.Fatal(err)
	}
	if n, err := store.Queries().CountNodeReportedStatusHistory(ctx, worker); err != nil || n != 2 {
		t.Fatalf("the history holds %d statuses, %v, want both", n, err)
	}
	if err := store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
	if got := store.Projection().NodeStatusVersion(worker); got != 2 {
		t.Fatalf("the projection holds version %d of the status of the node, want 2", got)
	}
	element := statetree.NodeReportedStatus(worker)
	leaf, ok := store.Trees().Forest.Leaf(statetree.StatusVersion(element, 2))
	if !ok {
		t.Fatal("the reported tree holds no version 2 of the status of the node")
	}
	decoded, err := apigen.DecodeStateLeaf(leaf)
	if err != nil || decoded.Value.NodeReportedStatus == nil || len(decoded.Value.NodeReportedStatus.Failures) != 1 {
		t.Fatalf("the leaf of the status = %+v, %v", decoded, err)
	}
	if _, ok := store.Trees().Forest.Leaf(statetree.StatusVersion(element, 1)); ok {
		t.Fatal("the reported tree still holds version 1 of the status of the node")
	}
}

func TestAStatusOfANodeIsInItsNormalForm(t *testing.T) {
	store, worker := reportStore(t)
	agent := apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_AGENT, Reason: "no binary"}
	for name, status := range map[string]apigen.NodeReportedStatus{
		"failures out of order": {NodeVersion: 1, Failures: []apigen.ReconcileFailure{proxyFailure("a"), agent}},
		"a part twice":          {NodeVersion: 1, Failures: []apigen.ReconcileFailure{proxyFailure("a"), proxyFailure("b")}},
		"accounts out of order": {NodeVersion: 1, Profile: apigen.Some(apigen.AppliedProfile{ProfileID: 4, Version: 1, SshMissingAccounts: []string{"zed", "ann"}})},
		"an account twice":      {NodeVersion: 1, Profile: apigen.Some(apigen.AppliedProfile{ProfileID: 4, Version: 1, SshMissingAccounts: []string{"ann", "ann"}})},
	} {
		_, err := statetest.StateNodeStatus(store, worker, 1, status)
		if err == nil {
			t.Fatalf("%s: the status was written", name)
		}
		wantNodeStatusRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_STATUS_FORM)
	}
}

func TestANodeStatesItsOwnStatusAlone(t *testing.T) {
	store, worker := reportStore(t)
	ctx := context.Background()
	status := apigen.NodeReportedStatus{NodeID: worker, NodeVersion: 1}
	create := apigen.NodeReportedStatusMutationOf(1, status)
	for name, author := range map[string]apigen.Author{
		"another node": store.Self(),
		"a user":       apigen.UserAuthor(1),
	} {
		_, err := store.Submit(ctx, state.Operation{Author: author, Group: nodeStatusGroup, Mutations: []apigen.Mutation{create}}).Wait(ctx)
		if err == nil {
			t.Fatalf("%s stated the status of the node", name)
		}
		if got := rejectionOf(t, err); got.Access == nil {
			t.Fatalf("%s: refusal = %+v (%v), want an access refusal", name, got, err)
		}
	}
	pending, _, err := statetest.RequestEnrollment(store, enrollmentReported("machine-a", "10.0.0.9"))
	if err != nil {
		t.Fatal(err)
	}
	_, err = statetest.StateNodeStatus(store, pending, 1, apigen.NodeReportedStatus{NodeVersion: 1})
	if got := rejectionOf(t, err); got.Access == nil {
		t.Fatalf("refusal of a status of a request for enrolment = %+v (%v), want an access refusal", got, err)
	}
	for name, ms := range map[string][]apigen.Mutation{
		"two statuses":       {create, create},
		"a report":           {statetest.NodeReport(store, worker, func(r *apigen.NodeReported) { r.HostAddresses = []apigen.IpAddress{addr("192.0.2.3")} })},
		"a delete":           {apigen.DeleteMutationOf(apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS, worker)},
		"an observed status": {apigen.Mutation{Header: apigen.MutationHeader{EntityType: apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, Kind: apigen.MutationKind_MUTATION_KIND_CREATE, EntityID: worker, Version: 1}}},
	} {
		_, err := store.Submit(ctx, state.Operation{Author: apigen.NodeAuthor(worker), Group: nodeStatusGroup, Mutations: ms}).Wait(ctx)
		if err == nil {
			t.Fatalf("%s: the write was made", name)
		}
		wantNodeStatusRule(t, err, apigen.GroupRule_GROUP_RULE_NODE_STATUS_SHAPE)
	}
}

func TestTheStatusOfANodeStaysAfterItsEvictionAndGoesWithNoNode(t *testing.T) {
	store, worker := reportStore(t)
	ctx := context.Background()
	if _, err := statetest.StateNodeStatus(store, worker, 1, apigen.NodeReportedStatus{NodeVersion: 1}); err != nil {
		t.Fatal(err)
	}
	if _, err := statetest.EvictNode(store, store.Self(), worker); err != nil {
		t.Fatal(err)
	}
	if held, err := store.Queries().LatestNodeReportedStatus(ctx, worker); err != nil || held == nil {
		t.Fatalf("the last status an evicted node stated = %+v, %v, want it kept", held, err)
	}
	_, err := statetest.StateNodeStatus(store, worker, 2, apigen.NodeReportedStatus{NodeVersion: 2})
	if got := rejectionOf(t, err); got.Access == nil {
		t.Fatalf("refusal of a status of an evicted node = %+v (%v), want an access refusal", got, err)
	}
}
