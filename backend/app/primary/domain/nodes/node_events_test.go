package nodes

import (
	"bytes"
	"context"
	"errors"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestUnknownHostInventoryPreservesLastReport(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	reported := apigen.NodeReported{Identifier: "worker", UnderlayAddress: mustAddr("192.0.2.2"), HostAddresses: addrs("203.0.113.2")}
	req, _ := mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	before := lastBlock(t, store)
	reported.HostAddresses = nil
	reported.HostAddressesUnknown = true
	wire, err := apigen.DecodeNodeReported(reported.Encode())
	if err != nil {
		t.Fatal(err)
	}
	node := ReportNode(store, reported.Identifier, *wire)
	if !reflect.DeepEqual(addrStrings(node.HostAddresses), []string{"203.0.113.2"}) || node.Meta.BlockSeq() != before {
		t.Fatal("unknown inventory cleared addresses or appended an event")
	}
	mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", *wire)
	if node = ReportNode(store, reported.Identifier, *wire); nodeVersion(t, store, node.ID) != 1 || node.ID != req.ID {
		t.Fatal("unknown inventory changed a pending enrollment")
	}
	wire.HostAddressesUnknown = false
	node = ReportNode(store, reported.Identifier, *wire)
	if len(node.HostAddresses) != 0 || nodeVersion(t, store, node.ID) != 2 {
		t.Fatal("known empty inventory did not clear old addresses")
	}
}

func TestEnrollmentCleanupGuardsRequestInsteadOfNodeVersion(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	reported := apigen.NodeReported{Identifier: "worker", UnderlayAddress: mustAddr("192.0.2.2")}
	req, _ := mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	at := req.CreatedAt.UnixMilli()
	reported.HostAddresses = addrs("203.0.113.2")
	ReportNode(store, reported.Identifier, reported)
	if err := EndEnrollmentRequest(store, store.Self(), req.ID, at, false); err != nil {
		t.Fatal(err)
	}
	if node := latestNodeEvent(t, store, reported.Identifier); node.Value.EnrollmentRequestedAt.Present || nodeVersion(t, store, node.NodeID) != 3 {
		t.Fatal("an interleaved node event prevented cancellation")
	}
	fresh, _ := mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	if fresh.CreatedAt.UnixMilli() <= at {
		t.Fatal("new request reused the old timestamp")
	}
	if err := EndEnrollmentRequest(store, store.Self(), req.ID, at, true); err != nil {
		t.Fatal(err)
	}
	if node := latestNodeEvent(t, store, reported.Identifier); node.Value.EnrollmentRequestedAt.Value.UnixMilli() != fresh.CreatedAt.UnixMilli() {
		t.Fatal("old session expired a newer request")
	}
}

// The time of the newest enrolment request is state: it stays on the node
// once the request ends, and the next request is given a later time.
func TestTheTimeOfTheLastEnrollmentRequestIsKeptOnTheNode(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	reported := apigen.NodeReported{Identifier: "worker", UnderlayAddress: mustAddr("192.0.2.2")}
	req, _ := mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	at := req.CreatedAt.UnixMilli()
	if node := latestNodeEvent(t, store, reported.Identifier); node.Value.LastEnrollmentRequestedAt.Value.UnixMilli() != at {
		t.Fatalf("the node of a new request holds %+v as the time of its last request, want %d", node.Value.LastEnrollmentRequestedAt, at)
	}
	if err := EndEnrollmentRequest(store, store.Self(), req.ID, at, false); err != nil {
		t.Fatal(err)
	}
	node := latestNodeEvent(t, store, reported.Identifier)
	if node.Value.EnrollmentRequestedAt.Present || node.Value.LastEnrollmentRequestedAt.Value.UnixMilli() != at {
		t.Fatalf("the ended request left %+v and %+v", node.Value.EnrollmentRequestedAt, node.Value.LastEnrollmentRequestedAt)
	}
	fresh, _ := mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	node = latestNodeEvent(t, store, reported.Identifier)
	if fresh.CreatedAt.UnixMilli() <= at || node.Value.LastEnrollmentRequestedAt.Value.UnixMilli() != fresh.CreatedAt.UnixMilli() {
		t.Fatalf("the next request is at %d after one at %d, and the node holds %+v", fresh.CreatedAt.UnixMilli(), at, node.Value.LastEnrollmentRequestedAt)
	}
}

func TestEnrollmentReportsHaveNoTrailingEvents(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	reported := apigen.NodeReported{Identifier: "worker", UnderlayAddress: mustAddr("192.0.2.2"), HostAddresses: addrs("203.0.113.2")}
	req, version := mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	if version != lastBlock(t, store) || nodeVersion(t, store, latestNodeEvent(t, store, reported.Identifier).NodeID) != 1 {
		t.Fatalf("request block = %d, want the block of the first node event", version)
	}
	if _, err := AcceptEnrollmentRequest(store, apigen.UserAuthor(1), req.ID, "worker", reported.Identifier, version); err != nil {
		t.Fatal(err)
	}
	hello := ReportNode(store, reported.Identifier, reported)
	if v := nodeVersion(t, store, hello.ID); v != 2 {
		t.Fatalf("first cluster hello version = %d, want 2", v)
	}
	if node := ReportNode(store, reported.Identifier, reported); nodeVersion(t, store, node.ID) != 2 {
		t.Fatal("reconnect appended an event")
	}
	reported.HostAddresses = addrs("203.0.113.3", "203.0.113.2", "203.0.113.2")
	node := ReportNode(store, reported.Identifier, reported)
	if v := nodeVersion(t, store, node.ID); v != 3 {
		t.Fatalf("address change version = %d, want 3", v)
	}
	reported.HostAddresses = addrs("203.0.113.2", "203.0.113.3")
	if node := ReportNode(store, reported.Identifier, reported); nodeVersion(t, store, node.ID) != 3 {
		t.Fatal("equivalent address set appended an event")
	}
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	before := fingerprint(t, store)
	if _, _, err := UpsertEnrollmentRequest(store, "192.0.2.2", "v2", reported); !errors.Is(err, ErrEnrollmentIdentifierEnrolled) {
		t.Fatalf("member hello = %v, want ErrEnrollmentIdentifierEnrolled", err)
	}
	if !bytes.Equal(before, fingerprint(t, store)) {
		t.Fatal("rejected member hello changed state or the last block")
	}
	select {
	case <-sub:
		t.Fatal("rejected member hello published")
	default:
	}
	if node := ReportNode(store, reported.Identifier, reported); nodeVersion(t, store, node.ID) != 3 || node.EnrollmentRequestedAt != 0 {
		t.Fatalf("member after rejected hello = %+v", node)
	}
}

func TestNodeObservedClockMonotonic(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := ensureNode(store, "primary", "primary", testUnderlay, "")
	before := lastBlock(t, store)
	SetNodeStatusByIdentifier(store, node.Identifier, true, node.CreatedAt)
	first := erru.Must(store.Queries().ListLatestNodeStatuses(context.Background()))[0]
	SetNodeStatusByIdentifier(store, node.Identifier, false, node.CreatedAt)
	second := erru.Must(store.Queries().ListLatestNodeStatuses(context.Background()))[0]
	if !second.UpdatedAt.Value.After(first.UpdatedAt.Value) || !first.UpdatedAt.Present {
		t.Fatalf("node clocks: %v, %v", first.UpdatedAt, second.UpdatedAt)
	}
	if lastBlock(t, store) != before+2 {
		t.Fatal("observed writes did not each cut one block")
	}
}

func TestEnrollmentCancellationExpiryAndAcceptedSessionCleanup(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	reported := apigen.NodeReported{Identifier: "worker", UnderlayAddress: mustAddr("192.0.2.2")}
	req, version := mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	if err := EndEnrollmentRequest(store, store.Self(), req.ID, req.CreatedAt.UnixMilli(), false); err != nil {
		t.Fatal(err)
	}
	node := latestNodeEvent(t, store, reported.Identifier)
	if node.Value.EnrollmentRequestedAt.Present || node.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED {
		t.Fatalf("cancelled node: %+v", node)
	}
	req, version = mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	if err := EndEnrollmentRequest(store, store.Self(), req.ID, req.CreatedAt.UnixMilli(), true); err != nil {
		t.Fatal(err)
	}
	node = latestNodeEvent(t, store, reported.Identifier)
	if node.Value.EnrollmentRequestedAt.Present || node.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUEST_EXPIRED {
		t.Fatalf("expired node: %+v", node)
	}
	req, version = mustUpsertEnrollmentRequest(t, store, "192.0.2.2", "v1", reported)
	requestedVersion := nodeVersion(t, store, latestNodeEvent(t, store, reported.Identifier).NodeID)
	if _, err := AcceptEnrollmentRequest(store, apigen.UserAuthor(1), req.ID, "worker", reported.Identifier, version); err != nil {
		t.Fatal(err)
	}
	accepted := latestNodeEvent(t, store, reported.Identifier)
	acceptedVersion := nodeVersion(t, store, accepted.NodeID)
	if acceptedVersion != requestedVersion+1 {
		t.Fatalf("accept appended %d versions, want one", acceptedVersion-requestedVersion)
	}
	if err := EndEnrollmentRequest(store, store.Self(), req.ID, req.CreatedAt.UnixMilli(), false); err != nil {
		t.Fatal(err)
	}
	if node = latestNodeEvent(t, store, reported.Identifier); nodeVersion(t, store, node.NodeID) != acceptedVersion {
		t.Fatal("accepted session cleanup appended a trailing event")
	}
	if _, _, err := UpsertEnrollmentRequest(store, "192.0.2.2", "v1", reported); !errors.Is(err, ErrEnrollmentIdentifierEnrolled) {
		t.Fatalf("member hello = %v, want ErrEnrollmentIdentifierEnrolled", err)
	}
	node = latestNodeEvent(t, store, reported.Identifier)
	if node.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL || node.Value.EnrollmentRequestedAt.Present || nodeVersion(t, store, node.NodeID) != acceptedVersion {
		t.Fatal("rejected member hello changed admitted node lifecycle")
	}
}

// nodeVersion counts the node's writes in the log.
func nodeVersion(t testing.TB, store *state.Engine, id uint64) int {
	t.Helper()
	ctx := context.Background()
	count := 0
	for _, b := range erru.Must(store.Queries().Blocks(ctx, 0, lastBlock(t, store))) {
		for m := range b.Mutations() {
			if m.Type() == apigen.CoreEntityType_CORE_ENTITY_NODE && m.EntityID() == id {
				count++
			}
		}
	}
	return count
}
