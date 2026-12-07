package clusterhandler

import (
	"context"
	"net/netip"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/instancesession"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// A node learns the id of the session it stated from the reply of its
// write: the container makes its token from that id.
func TestTheReplyOfAWriteNamesTheEntitiesItCreated(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { store.Close() })
	node := nodestest.EnsureNode(store, "worker", "worker-id", netip.MustParseAddr("10.0.0.2"), "")
	account := &apigen.ServiceAccount{Name: "deployer"}
	receipt, err := store.Submit(context.Background(), state.Operation{
		Author: store.Self(), Group: apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES,
		Mutations: []apigen.Mutation{func() apigen.Mutation {
			m := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{ServiceAccount: account}})
			m.Header.Version = 1
			return m
		}()},
	}).Wait(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	spec := statetest.NonEmptySpec()
	spec.ServiceAccount = apigen.Some(receipt.Applied[0].Mutation.EntityID())
	dep := statetest.MustCreateStoppedDeploymentForNode(store, apigen.Context{}, 1, "web", node.ID, spec)
	inst := statetest.CreateInstance(store, dep.Deployment.ID, dep.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)

	sess := newSession(context.Background(), func() {}, node.ID, "worker-id", instancePredicateForNode(node.ID), store, &sessionNetMapProvider{})
	stated := apigen.InstanceSession{ServiceAccountID: spec.ServiceAccount.Value, InstanceID: inst.ID, NodeID: node.ID, SecretHash: instancesession.SecretHash("secret")}
	m := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{InstanceSession: &stated}})
	m.Header.Version = 1
	sess.handleWrite(&apigen.NodeWrite{Seq: 1, Write: apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_INSTANCE_SESSION, Mutations: []apigen.Mutation{m}}})
	reply := (<-sess.outbox).WriteReply.Value
	if reply.Refused.Present || len(reply.EntityIds) != 1 {
		t.Fatalf("the reply = %+v, want the id of one session", reply)
	}
	held, err := store.Queries().GetInstanceSession(context.Background(), reply.EntityIds[0])
	if err != nil || held.Value.InstanceID != inst.ID {
		t.Fatalf("the session the reply names = %+v, %v", held, err)
	}
}
