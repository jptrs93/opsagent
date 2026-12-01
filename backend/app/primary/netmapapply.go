package primary

import (
	"context"
	"fmt"
	"log/slog"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/app/primary/nodepublisher"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

type netApplier struct {
	nodeID               uint64
	snapshotAndSubscribe func(nodeID uint64) (*projection.Net, <-chan *projection.Net, func())
	recordApplied        func(nodeID uint64, appliedSeq int64)
	reconcile            func(network.Topology) error
	setPolicyRules       func([]network.PolicyRule) error
	setNetproxyPublish   func([]network.IngressPublish) error
	retryDelay           time.Duration
}

func newNetApplier(nodeID uint64, publisher *nodepublisher.Publisher) *netApplier {
	return &netApplier{
		nodeID:               nodeID,
		snapshotAndSubscribe: publisher.SnapshotAndSubscribeNet,
		recordApplied:        publisher.RecordApplied,
		reconcile:            network.Default.ReconcileTopology,
		setPolicyRules:       network.Default.SetPolicyRules,
		setNetproxyPublish:   network.Default.SetNetproxyPublish,
		retryDelay:           15 * time.Second,
	}
}

func (a *netApplier) run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "NetmapApplier")
	pending, updates, unsubscribe := a.snapshotAndSubscribe(a.nodeID)
	defer unsubscribe()
	var retry <-chan time.Time
	for {
		if pending != nil {
			if err := a.apply(pending); err != nil {
				slog.ErrorContext(ctx, fmt.Sprintf("applying the network of the projection on primary node failed seq=%d", pending.Seq), "err", err)
				retry = time.After(a.retryDelay)
			} else {
				slog.InfoContext(ctx, fmt.Sprintf("applied the network of the projection on primary node seq=%d", pending.Seq))
				a.recordApplied(a.nodeID, pending.Seq)
				pending = nil
				retry = nil
			}
		}
		select {
		case <-ctx.Done():
			return
		case next, ok := <-updates:
			if !ok {
				return
			}
			pending = next
		case <-retry:
			retry = nil
		}
	}
}

func (a *netApplier) apply(net *projection.Net) error {
	return net.Remote.Apply(a.reconcile, a.setPolicyRules, a.setNetproxyPublish)
}
