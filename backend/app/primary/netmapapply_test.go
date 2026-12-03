package primary

import (
	"context"
	"errors"
	"net/netip"
	"slices"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

func testNetApplier(t *testing.T, reconcile func(network.Topology) error) (*netApplier, network.Prefix, chan *projection.Net, chan int64) {
	t.Helper()
	updates := make(chan *projection.Net, 4)
	applied := make(chan int64, 16)
	prefix := network.GeneratePrefix()
	return &netApplier{
		nodeID: 1,
		snapshotAndSubscribe: func(nodeID uint64) (*projection.Net, <-chan *projection.Net, func()) {
			if nodeID != 1 {
				t.Errorf("subscribed as node %d, want 1", nodeID)
			}
			return targetedNet(prefix, 1, 5), updates, func() {}
		},
		recordApplied: func(nodeID uint64, appliedBlockSeq int64) {
			if nodeID != 1 {
				t.Errorf("recorded applied for node %d, want 1", nodeID)
			}
			applied <- appliedBlockSeq
		},
		reconcile:          reconcile,
		setPolicyRules:     func([]network.PolicyRule) error { return nil },
		setNetproxyPublish: func([]network.IngressPublish) error { return nil },
		retryDelay:         5 * time.Millisecond,
	}, prefix, updates, applied
}

func targetedNet(prefix network.Prefix, nodeID uint64, blockSeq int64) *projection.Net {
	return &projection.Net{
		BlockSeq: blockSeq,
		Prefix:   prefix,
		Remote:   network.Remote{Topology: network.Topology{Prefix: prefix, LocalNodeID: int32(nodeID), LocalWGPort: 51833}},
	}
}

func waitApplied(t *testing.T, applied chan int64, want int64) {
	t.Helper()
	select {
	case got := <-applied:
		if got != want {
			t.Fatalf("applied block %d, want %d", got, want)
		}
	case <-time.After(5 * time.Second):
		t.Fatalf("timed out waiting for applied block %d", want)
	}
}

func TestNetApplierAppliesSnapshotAndUpdates(t *testing.T) {
	var topologies []network.Topology
	applier, prefix, updates, applied := testNetApplier(t, func(topology network.Topology) error {
		topologies = append(topologies, topology)
		return nil
	})
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	done := make(chan struct{})
	go func() {
		defer close(done)
		applier.run(ctx)
	}()

	waitApplied(t, applied, 5)
	updates <- targetedNet(prefix, 1, 9)
	waitApplied(t, applied, 9)
	cancel()
	<-done

	if len(topologies) != 2 {
		t.Fatalf("reconciled %d topologies, want 2", len(topologies))
	}
	for _, topology := range topologies {
		if topology.LocalNodeID != 1 || topology.Prefix != prefix {
			t.Fatalf("topology = %+v", topology)
		}
	}
}

func TestNetApplierAppliesPolicyRulesAndPublishAfterTheTopology(t *testing.T) {
	var rules [][]network.PolicyRule
	var publishes [][]network.IngressPublish
	var order []string
	applier, prefix, updates, applied := testNetApplier(t, func(network.Topology) error {
		order = append(order, "topology")
		return nil
	})
	applier.setPolicyRules = func(r []network.PolicyRule) error {
		order = append(order, "rules")
		rules = append(rules, r)
		return nil
	}
	applier.setNetproxyPublish = func(p []network.IngressPublish) error {
		order = append(order, "publish")
		publishes = append(publishes, p)
		return nil
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	done := make(chan struct{})
	go func() {
		defer close(done)
		applier.run(ctx)
	}()

	waitApplied(t, applied, 5)
	want := network.PolicyRule{
		Source:      network.PolicyPeer{SpaceID: 2},
		Destination: network.PolicyPeer{SpaceID: 3, DeploymentID: 7},
		Ports:       []network.PortMatch{{Protocol: 6, Port: 443}},
	}
	wantPublish := network.IngressPublish{Address: netip.MustParseAddr("203.0.113.10"), Port: 443}
	next := targetedNet(prefix, 1, 9)
	next.Remote.Rules = []network.PolicyRule{want}
	next.Remote.Publish = []network.IngressPublish{wantPublish}
	updates <- next
	waitApplied(t, applied, 9)
	cancel()
	<-done

	if len(rules) != 2 || len(rules[0]) != 0 || len(rules[1]) != 1 {
		t.Fatalf("policy rule applications = %v", rules)
	}
	got := rules[1][0]
	if got.Source != want.Source || got.Destination != want.Destination || len(got.Ports) != 1 || got.Ports[0] != want.Ports[0] {
		t.Fatalf("applied rule = %+v, want %+v", got, want)
	}
	if len(publishes) != 2 || len(publishes[0]) != 0 || len(publishes[1]) != 1 || publishes[1][0] != wantPublish {
		t.Fatalf("publish applications = %v", publishes)
	}
	if !slices.Equal(order, []string{"topology", "rules", "publish", "topology", "rules", "publish"}) {
		t.Fatalf("applied in the order %v, want the topology, then the rules, then the publish set", order)
	}
}

func TestNetApplierRetriesFailedReconcile(t *testing.T) {
	fails := 2
	applier, _, _, applied := testNetApplier(t, func(network.Topology) error {
		if fails > 0 {
			fails--
			return errors.New("kernel says no")
		}
		return nil
	})
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	done := make(chan struct{})
	go func() {
		defer close(done)
		applier.run(ctx)
	}()

	waitApplied(t, applied, 5)
	cancel()
	<-done

	if fails != 0 {
		t.Fatalf("reconcile failures remaining = %d, want 0", fails)
	}
	select {
	case blockSeq := <-applied:
		t.Fatalf("unexpected extra applied block %d", blockSeq)
	default:
	}
}

func TestNetApplierReplacesPendingNetWhileRetrying(t *testing.T) {
	var allow atomic.Bool
	failures := make(chan struct{}, 16)
	applier, prefix, updates, applied := testNetApplier(t, func(network.Topology) error {
		if !allow.Load() {
			failures <- struct{}{}
			return errors.New("kernel says no")
		}
		return nil
	})
	applier.retryDelay = time.Hour
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	done := make(chan struct{})
	go func() {
		defer close(done)
		applier.run(ctx)
	}()

	select {
	case <-failures:
	case <-time.After(5 * time.Second):
		t.Fatal("timed out waiting for first reconcile failure")
	}
	allow.Store(true)
	updates <- targetedNet(prefix, 1, 9)
	waitApplied(t, applied, 9)
	cancel()
	<-done
}
