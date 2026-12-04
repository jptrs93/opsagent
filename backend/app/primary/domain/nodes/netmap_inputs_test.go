package nodes

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func testPolicy() *apigen.NetworkPolicy {
	return &apigen.NetworkPolicy{
		Action:      apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW,
		Source:      apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Space: &apigen.SpacePeer{SpaceID: 2}}}},
		Destination: apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Deployment: &apigen.DeploymentPeer{DeploymentID: 7}}}},
		Ports:       []apigen.NetPortMatch{{Protocol: apigen.NetProtocol_NET_PROTOCOL_TCP, Range: apigen.PortRange{Start: 8080, End: 8080}}},
	}
}

func TestNetworkPolicyWriteAdvancesTheSequence(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	before := lastBlock(t, store)
	createNetworkPolicyForTest(store, testPolicy(), apigen.UserAuthor(1))
	policies := erru.Must(store.Queries().ListNetworkPolicies(context.Background()))
	if len(policies) != 1 || policies[0].NetworkPolicyID != 1 {
		t.Fatalf("policies = %+v, want the created policy", policies)
	}
	if lastBlock(t, store) <= before {
		t.Fatal("the policy write did not advance the last block")
	}
}

func createNetworkPolicyForTest(s *state.Engine, policy *apigen.NetworkPolicy, author apigen.Author) *pq.NetworkPolicyEvent {
	ctx := context.Background()
	var event *pq.NetworkPolicyEvent
	erru.Must(0, state.Write(s, author, func(q *pq.Queries, b *state.Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
		if err != nil {
			return err
		}
		value := *policy
		applied := b.Apply(ctx, pq.NetworkPolicyMutation(pq.Create, id, value))
		event = &pq.NetworkPolicyEvent{NetworkPolicyID: id, Meta: applied[0].Metadata, Value: value}
		return nil
	}))
	return event
}
