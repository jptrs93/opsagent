package clusterserver

import (
	"context"
	"crypto/rand"
	"net/netip"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/clusterhandler"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/app/primary/nodepublisher"
	"github.com/jptrs93/opsagent/backend/lib/inproc"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// A node inside the process of the primary speaks the cluster protocol to
// the cluster handler with no socket and no certificate: the connection is
// its identity. The handler takes its session as that of any node. It
// records the connection and the hello, sends the snapshot, and submits a
// write the node states with the node as its author.
func TestANodeInsideTheProcessIsASessionOfTheClusterHandler(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	node := nodestest.EnsureNode(store, "m1", "m1", netip.MustParseAddr("10.0.0.1"), "")
	spec := statetest.SpecWithVersion("1")
	spec.Container().Source = apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "docker.io/library/nginx"}}}
	dep := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, 1, "web", node.ID, spec)
	inst := statetest.NonFinalInstances(store, dep.Deployment.ID)[0]
	publisher, err := nodepublisher.New(store)
	if err != nil {
		t.Fatal(err)
	}
	go publisher.Run(ctx)
	handler := clusterhandler.New(store, nil, nil, nil, network.Prefix{}, publisher, nil, nil)
	capi := apigen.NewOpsagentClusterV1Capi(inproc.URL, apigen.WithOpsagentClusterV1CapiHTTPClient(ServeLocal(ctx, handler, "m1")))

	key := make([]byte, 32)
	rand.Read(key)
	out := make(chan *apigen.MsgToPrimary, 4)
	out <- &apigen.MsgToPrimary{ClusterHello: apigen.Some(apigen.ClusterHello{
		ClusterProtocolVersion: apigen.ClusterProtocolVersion,
		OpendeployVersion:      "v9.9.9",
	})}
	reqs := func(yield func(*apigen.MsgToPrimary, error) bool) {
		for {
			select {
			case <-ctx.Done():
				return
			case msg := <-out:
				if !yield(msg, nil) {
					return
				}
			}
		}
	}
	status := func(seq, instanceID uint64) *apigen.MsgToPrimary {
		st := apigen.InstanceStatus{InstanceID: instanceID, Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})}
		st.BumpUpdatedAt()
		return &apigen.MsgToPrimary{Write: apigen.Some(apigen.NodeWrite{Seq: seq, Write: apigen.WriteRequest{
			OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES,
			Mutations:        []apigen.Mutation{apigen.InstanceStatusMutationOf(1, st)},
		}})}
	}
	blocks, unsubscribe := state.SubscribeBlocks(store)
	defer unsubscribe()
	deadline := time.AfterFunc(20*time.Second, cancel)
	defer deadline.Stop()
	stage := 0
	for msg, err := range capi.PostV1ClusterConnect(ctx, reqs) {
		if err != nil {
			t.Fatalf("at stage %d the session ended: %v", stage, err)
		}
		switch {
		case stage == 0:
			if msg.ClusterProtocolVersion != apigen.ClusterProtocolVersion {
				t.Fatalf("the head of the session is %+v", msg)
			}
			stage = 1
		case stage == 1 && msg.NodeSnapshot.Present:
			if !msg.NodeSnapshot.Value.Tree.Present {
				t.Fatal("the snapshot holds no tree")
			}
			out <- status(1, inst.ID)
			stage = 2
		case stage == 2 && msg.WriteReply.Present:
			if reply := msg.WriteReply.Value; reply.Seq != 1 || reply.Refused.Present {
				t.Fatalf("the write of the node's own instance was answered with %+v", reply)
			}
			out <- status(2, 999)
			stage = 3
		case stage == 3 && msg.WriteReply.Present:
			reply := msg.WriteReply.Value
			if access := reply.Refused.Value.Rejection.Value.Access; reply.Seq != 2 || access == nil || len(access.Items) != 1 {
				t.Fatalf("the write of an instance the node does not run was answered with %+v", reply)
			}
			// The session is open here: leaving the loop ends it, and the
			// primary then writes the node as not connected.
			if got, err := store.Queries().LatestNodeObservedStatus(ctx, node.ID); err != nil || !got.IsConnected || got.RemoteAddress != "" {
				t.Fatalf("the status of the node = %+v, %v, want it connected with no remote address", got, err)
			}
			stage = 4
		}
		if stage == 4 {
			break
		}
	}
	if stage != 4 {
		t.Fatalf("the session ended at stage %d", stage)
	}
	if got, err := store.Queries().GetLatestInstanceStatus(ctx, inst.ID); err != nil || got.Runner.Value.Status != apigen.RunningStatus_RUNNING_STATUS_RUNNING {
		t.Fatalf("the status of the instance = %+v, %v", got, err)
	}
	var stated bool
	for !stated {
		select {
		case block := <-blocks:
			for event := range block.Events() {
				h := event.Header
				if h.OperationGroupID == apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES {
					if h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || h.Author != node.ID {
						t.Fatalf("the event of the write has the header %+v, want the node as its author", h)
					}
					stated = true
				}
			}
		default:
			t.Fatal("no block holds the write of the node")
		}
	}
}
