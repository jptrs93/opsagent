package webuihandler

import (
	"context"
	"io"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/clusterhandler"
	"github.com/jptrs93/opsagent/backend/lib/metrics/metricstore"
)

// oneNode is the sessions of a cluster in which one node has a session. The
// node answers from the stores a test gives it, and has no logs.
type oneNode struct {
	id          uint64
	metrics     *metricstore.Store
	nodeMetrics *metricstore.NodeStore
}

// sessionOf gives the handler the session of one node, and returns it.
func sessionOf(h *Handler, nodeID uint64) *oneNode {
	n, ok := h.Cluster.(*oneNode)
	if !ok {
		n = &oneNode{}
		h.Cluster = n
	}
	n.id = nodeID
	return n
}

func (n *oneNode) away(nodeID uint64) error {
	if nodeID != n.id {
		return &clusterhandler.NodeNotConnectedError{NodeID: nodeID}
	}
	return nil
}

func (n *oneNode) ConnectedNodes() map[uint64]time.Time {
	return map[uint64]time.Time{n.id: time.Now()}
}

func (n *oneNode) RequestLogs(nodeID uint64, _ *apigen.MsgToSecondary) (io.ReadCloser, error) {
	return nil, &clusterhandler.NodeNotConnectedError{NodeID: nodeID}
}

func (n *oneNode) RequestLogQuery(_ context.Context, nodeID uint64, _ *apigen.LogQueryRequest) (*apigen.LogQueryResponse, error) {
	return nil, &clusterhandler.NodeNotConnectedError{NodeID: nodeID}
}

func (n *oneNode) RequestMetricsQuery(ctx context.Context, nodeID uint64, req *apigen.MetricsQueryRequest) (*apigen.MetricsQueryResponse, error) {
	if err := n.away(nodeID); err != nil || n.metrics == nil {
		return nil, &clusterhandler.NodeNotConnectedError{NodeID: nodeID}
	}
	return n.metrics.QueryResponse(ctx, req)
}

func (n *oneNode) RequestMetricsLatest(_ context.Context, nodeID uint64) (*apigen.MetricsLatestResponse, error) {
	if err := n.away(nodeID); err != nil || n.metrics == nil {
		return nil, &clusterhandler.NodeNotConnectedError{NodeID: nodeID}
	}
	return n.metrics.LatestResponse(), nil
}

func (n *oneNode) RequestNodeMetricsQuery(ctx context.Context, nodeID uint64, req *apigen.NodeMetricsQueryRequest) (*apigen.NodeMetricsQueryResponse, error) {
	if err := n.away(nodeID); err != nil || n.nodeMetrics == nil {
		return nil, &clusterhandler.NodeNotConnectedError{NodeID: nodeID}
	}
	return n.nodeMetrics.QueryResponse(ctx, req)
}

func (n *oneNode) RequestNodeMetricsLatest(_ context.Context, nodeID uint64) (*apigen.NodeMetricsLatestResponse, error) {
	if err := n.away(nodeID); err != nil || n.nodeMetrics == nil {
		return nil, &clusterhandler.NodeNotConnectedError{NodeID: nodeID}
	}
	return n.nodeMetrics.LatestResponse(), nil
}
