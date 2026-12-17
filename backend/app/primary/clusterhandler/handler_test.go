package clusterhandler

import (
	"bytes"
	"context"
	"errors"
	"net/netip"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestBuildAllowedRefs(t *testing.T) {
	secret := apigen.ValueRef{ID: 7, Version: 2}
	config := apigen.ValueRef{ID: 9, Version: 1}
	refs := buildAllowedRefs([]apigen.InstanceState{{
		Instance: apigen.Instance{ID: 99},
		Config: apigen.DeploymentRecord{
			Deployment: apigen.Deployment{ID: 42, Spec: apigen.DeploymentSpec{Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
				Source: apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{NixImageBuild: &apigen.NixImageBuild{Repo: "github.com/acme/app", Flake: "flake.nix"}}},
				Runtime: apigen.ContainerRuntime{EnvVars: map[string]apigen.EnvVar{
					"SECRET": {Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: secret.Secret()}}},
					"CONFIG": {Value: apigen.EnvVarValueOneof{PlainValue: &apigen.PlainValueEnv{PlainValue: config.PlainValue()}}},
					"ASSET":  {Value: apigen.EnvVarValueOneof{Asset: &apigen.AssetEnv{Asset: apigen.AssetRef{AssetID: 3, Version: 1}}}},
				}, AssetMounts: []apigen.AssetMount{{Asset: apigen.AssetRef{AssetID: 4, Version: 5}, ContainerPath: "/etc/nginx/nginx.conf", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY}}},
			}}}}},
		},
	}})

	if !refs.instanceAllowed(99) {
		t.Fatal("instance id should be allowed")
	}
	if !refs.deploymentAllowed(42) {
		t.Fatal("deployment id should be allowed")
	}
	if !refs.allPlainValuesAllowed([]apigen.ValueRef{config}) || refs.allPlainValuesAllowed([]apigen.ValueRef{{ID: 10, Version: 1}}) {
		t.Fatal("config refs not scoped correctly")
	}
	if !refs.assetAllowed(apigen.ValueRef{ID: 3, Version: 1}) || !refs.assetAllowed(apigen.ValueRef{ID: 4, Version: 5}) || refs.assetAllowed(apigen.ValueRef{ID: 4, Version: 4}) {
		t.Fatal("asset refs not scoped correctly")
	}
	if !refs.usesGithub {
		t.Fatal("GitHub credentials should be allowed for GitHub-backed deployments")
	}
}

// A session submits the write a node states with the node as its author,
// and answers it: a write that names an instance of another node is refused
// whole and the reply names the mutation, and a write of the node's own
// instance is made.
func TestSessionSubmitsAWriteAsItsNodeAndAnswersIt(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	m1Node := nodestest.EnsureNode(store, "m1", "m1", netip.MustParseAddr("10.0.0.1"), "")
	m2Node := nodestest.EnsureNode(store, "m2", "m2", netip.MustParseAddr("10.0.0.2"), "")
	spec := statetest.SpecWithVersion("1")
	spec.Container().Source = apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "docker.io/library/nginx"}}}
	m1 := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, 1, "web", m1Node.ID, spec)
	m2 := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, 1, "web-2", m2Node.ID, spec)
	m1Inst := statetest.CreateInstance(store, m1.Deployment.ID, m1.Version(), m1Node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	m2Inst := statetest.CreateInstance(store, m2.Deployment.ID, m2.Version(), m2Node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)

	sess := newSession(context.Background(), func() {}, m1Node.ID, "m1", instancePredicateForNode(m1Node.ID), store, &sessionNetMapProvider{})
	running := func(instanceID uint64) apigen.Mutation {
		st := apigen.InstanceStatus{InstanceID: instanceID, Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})}
		st.BumpUpdatedAt()
		return apigen.InstanceStatusMutationOf(1, st)
	}
	state := func(seq uint64, ms ...apigen.Mutation) apigen.NodeWriteReply {
		t.Helper()
		sess.handleWrite(&apigen.NodeWrite{Seq: seq, Write: apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES, Mutations: ms}})
		msg := <-sess.outbox
		if !msg.WriteReply.Present || msg.WriteReply.Value.Seq != seq {
			t.Fatalf("write %d was answered with %+v", seq, msg)
		}
		return msg.WriteReply.Value
	}
	reply := state(1, running(m2Inst.ID), running(m1Inst.ID))
	if access := reply.Refused.Value.Rejection.Value.Access; !reply.Refused.Present || access == nil || len(access.Items) != 1 || access.Items[0].Mutation != 0 {
		t.Fatalf("a write that names an instance of another node was answered with %+v", reply)
	}
	for _, id := range []uint64{m1Inst.ID, m2Inst.ID} {
		if _, err := store.Queries().GetLatestInstanceStatus(context.Background(), id); err == nil {
			t.Fatalf("the refused write wrote a status of instance %d", id)
		}
	}
	if reply := state(2, running(m1Inst.ID)); reply.Refused.Present {
		t.Fatalf("a write of the node's own instance was refused: %+v", reply.Refused.Value)
	}
	if got, err := store.Queries().GetLatestInstanceStatus(context.Background(), m1Inst.ID); err != nil || got.Runner.Value.Status != apigen.RunningStatus_RUNNING_STATUS_RUNNING {
		t.Fatalf("the status of the node's own instance = %v, %v", got, err)
	}
	if reply := state(3, apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_SPACE, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Space: &apigen.Space{Name: "x"}}})); !reply.Refused.Present {
		t.Fatal("a node wrote a mutation that the group of instance statuses does not take")
	}
}

func TestSessionRoutingUsesNodeID(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	node := nodestest.EnsureNode(store, "secondary", "secondary-cn", netip.MustParseAddr("10.0.0.2"), "")
	handler := New(store, nil, nil, nil, network.Prefix{}, nil, nil)
	sess := newSession(context.Background(), func() {}, node.ID, "secondary-cn", instancePredicateForNode(node.ID), store, &sessionNetMapProvider{})
	handler.registerSession(node.ID, "secondary-cn", sess)
	t.Cleanup(func() { handler.unregisterSession(node.ID, "secondary-cn", sess) })

	if sess.NodeID != node.ID {
		t.Fatalf("session node ID = %d, want %d", sess.NodeID, node.ID)
	}
	if _, ok := handler.ConnectedNodes()[node.ID]; !ok {
		t.Fatalf("node %d was not recorded as connected", node.ID)
	}

	req := &apigen.MsgToSecondary{DeploymentLogRequest: apigen.Some(apigen.DeploymentLogRequest{})}
	reader, err := handler.RequestLogs(node.ID, req)
	if err != nil {
		t.Fatalf("request logs: %v", err)
	}
	defer reader.Close()
	if !strings.HasPrefix(req.DeploymentLogRequest.Value.RequestID, "secondary-cn-") {
		t.Fatalf("request ID = %q, want secondary CN prefix", req.DeploymentLogRequest.Value.RequestID)
	}

	queryReq := &apigen.LogQueryRequest{DeploymentID: 7}
	type queryResult struct {
		resp *apigen.LogQueryResponse
		err  error
	}
	resCh := make(chan queryResult, 1)
	go func() {
		resp, err := handler.RequestLogQuery(context.Background(), node.ID, queryReq)
		resCh <- queryResult{resp, err}
	}()
	// Drain frames the way the session send-loop would until the query frame
	// appears, then reply as the secondary.
	var frame *apigen.MsgToSecondary
	for frame = <-sess.outbox; !frame.LogQueryRequest.Present; frame = <-sess.outbox {
	}
	if !strings.HasPrefix(frame.LogQueryRequest.Value.RequestID, "secondary-cn-") {
		t.Fatalf("log query frame = %+v, want secondary CN request ID", frame)
	}
	sess.handleIncoming(&apigen.MsgToPrimary{
		LogQueryResponse: apigen.Some(apigen.LogQueryResponse{Stats: apigen.Some(apigen.LogQueryStats{MatchedRows: 3})}),
		LogRequestID:     apigen.Some(frame.LogQueryRequest.Value.RequestID),
	})
	res := <-resCh
	if res.err != nil || res.resp == nil || res.resp.Stats.Value.MatchedRows != 3 {
		t.Fatalf("log query result = %+v, err = %v", res.resp, res.err)
	}

	_, err = handler.RequestLogs(node.ID+1, &apigen.MsgToSecondary{DeploymentLogRequest: apigen.Some(apigen.DeploymentLogRequest{})})
	var notConnected *NodeNotConnectedError
	if !errors.As(err, &notConnected) || notConnected.NodeID != node.ID+1 {
		t.Fatalf("missing node error = %v, want node ID %d", err, node.ID+1)
	}
}

func TestSessionSubmitsTheReportOfItsNode(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	primary := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("192.0.2.1"), "")
	secondary := nodestest.EnsureNode(store, "secondary", "secondary-cn", netip.MustParseAddr("192.0.2.2"), statetest.WGKeyOf("secondary"))
	sess := newSession(context.Background(), func() {}, secondary.ID, secondary.Identifier, instancePredicateForNode(secondary.ID), store, &sessionNetMapProvider{})

	report := func(seq uint64, underlay string) apigen.NodeWriteReply {
		t.Helper()
		m := statetest.NodeReport(store, secondary.ID, func(r *apigen.NodeReported) { r.UnderlayAddress = apigen.AddrOf(netip.MustParseAddr(underlay)) })
		sess.handleIncoming(&apigen.MsgToPrimary{Write: apigen.Some(apigen.NodeWrite{Seq: seq, Write: apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_NODE_REPORT, Mutations: []apigen.Mutation{m}}})})
		msg := <-sess.outbox
		if !msg.WriteReply.Present || msg.WriteReply.Value.Seq != seq {
			t.Fatalf("write %d was answered with %+v", seq, msg)
		}
		return msg.WriteReply.Value
	}
	if reply := report(1, "192.0.2.3"); reply.Refused.Present {
		t.Fatalf("the report of the node was refused: %+v", reply.Refused.Value)
	}
	if got := nodeAddresses(t, store, secondary.ID); len(got) != 1 || got[0] != "192.0.2.3" {
		t.Fatalf("secondary addresses = %v, want [192.0.2.3]", got)
	}
	if got := nodeAddresses(t, store, primary.ID); len(got) != 1 || got[0] != "192.0.2.1" {
		t.Fatalf("primary addresses = %v, want [192.0.2.1]", got)
	}
	if reply := report(2, "2001:db8::3"); !reply.Refused.Present {
		t.Fatal("a report of another address family than the cluster was written")
	}
	if got := nodeAddresses(t, store, secondary.ID); len(got) != 1 || got[0] != "192.0.2.3" {
		t.Fatalf("a refused report changed secondary addresses to %v", got)
	}

	sess.handleIncoming(&apigen.MsgToPrimary{ClusterHello: apigen.Some(apigen.ClusterHello{ClusterProtocolVersion: apigen.ClusterProtocolVersion, OpendeployVersion: "v9.9.9"})})
	if got := nodeAddresses(t, store, secondary.ID); len(got) != 1 || got[0] != "192.0.2.3" {
		t.Fatalf("a hello changed secondary addresses to %v", got)
	}
}

func TestSessionRejectsClusterProtocolMismatch(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	secondary := nodestest.EnsureNode(store, "secondary", "secondary-cn", netip.MustParseAddr("10.0.0.2"), "")
	cancelled := false
	sess := newSession(context.Background(), func() { cancelled = true }, secondary.ID, secondary.Identifier, instancePredicateForNode(secondary.ID), store, &sessionNetMapProvider{})

	sess.handleIncoming(&apigen.MsgToPrimary{ClusterHello: apigen.Some(apigen.ClusterHello{ClusterProtocolVersion: apigen.ClusterProtocolVersion - 1})})
	if !cancelled {
		t.Fatal("cluster protocol mismatch did not cancel session")
	}
}

func nodeAddresses(t *testing.T, store *state.Engine, nodeID uint64) []string {
	t.Helper()
	for _, node := range nodes.ListNodes(store.Queries()) {
		if node.ID == nodeID {
			if addr := node.UnderlayAddress.Addr(); addr.IsValid() {
				return []string{addr.String()}
			}
			return nil
		}
	}
	t.Fatalf("node %d not found", nodeID)
	return nil
}

func TestAHelloStatesTheSigningKeyOfAWorker(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	worker := nodestest.EnsureNode(store, "secondary", "secondary-cn", netip.MustParseAddr("10.0.0.2"), "")
	sess := newSession(context.Background(), func() {}, worker.ID, worker.Identifier, instancePredicateForNode(worker.ID), store, &sessionNetMapProvider{})
	hello := func(protocol uint32, key []byte) {
		h := apigen.ClusterHello{ClusterProtocolVersion: protocol}
		if key != nil {
			h.SigningPublicKey = apigen.Some(key)
		}
		sess.handleIncoming(&apigen.MsgToPrimary{ClusterHello: apigen.Some(h)})
	}
	held := func() []byte {
		keys, err := store.Queries().ListMigrationNodeKeys(t.Context())
		if err != nil {
			t.Fatal(err)
		}
		if len(keys) > 1 {
			t.Fatalf("keys of %d nodes are held, want those of the worker alone", len(keys))
		}
		return keys[worker.ID]
	}
	first, second := bytes.Repeat([]byte{1}, 32), bytes.Repeat([]byte{2}, 32)
	hello(apigen.ClusterProtocolVersion, nil)
	if held() != nil {
		t.Fatal("a hello that states no key recorded one")
	}
	hello(apigen.ClusterProtocolVersion-1, first)
	if held() != nil {
		t.Fatal("a hello of another protocol recorded a key")
	}
	hello(apigen.ClusterProtocolVersion, first)
	hello(apigen.ClusterProtocolVersion, first)
	if !bytes.Equal(held(), first) {
		t.Fatalf("held %x, want the key the worker stated", held())
	}
	hello(apigen.ClusterProtocolVersion, second)
	if !bytes.Equal(held(), second) {
		t.Fatalf("held %x, want the key the worker stated last", held())
	}
	hello(apigen.ClusterProtocolVersion, nil)
	if !bytes.Equal(held(), second) {
		t.Fatal("a hello that states no key removed the one held")
	}
	short := apigen.MsgToPrimary{ClusterHello: apigen.Some(apigen.ClusterHello{SigningPublicKey: apigen.Some(first[:31])})}
	if short.Validate() == nil {
		t.Fatal("a frame with a signing key of 31 bytes is valid")
	}
}
