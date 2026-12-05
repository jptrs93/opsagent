package state

import (
	"context"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// Node is a node as the rules and the handlers read it.
type Node struct {
	Meta                  apigen.WriteMetadata
	EnrollmentRequestedAt int64
	ID                    uint64
	Name                  string
	Identifier            string
	Status                apigen.NodeLifecycleStatus
	Roles                 []apigen.NodeRole
	UnderlayAddress       apigen.IpAddress
	WGPublicKey           string
	CreatedAt             time.Time
	EnrolledAt            time.Time
	HostAddresses         []apigen.IpAddress
}

// NodeOf is the node of a row.
func NodeOf(r pq.CurrentNode) *Node {
	e := r.Event
	return &Node{
		Meta:                  e.Meta,
		EnrollmentRequestedAt: enrollmentRequestedAt(e.Value.EnrollmentRequestedAt), ID: e.NodeID, Name: e.Value.Operator.Name, Identifier: e.Value.Reported.Identifier,
		Status: e.Value.Status, Roles: e.Value.Operator.Roles, UnderlayAddress: e.Value.Reported.UnderlayAddress, WGPublicKey: e.Value.Reported.WgPublicKey,
		CreatedAt: time.UnixMilli(e.Meta.CreatedTime), EnrolledAt: e.Value.Operator.EnrolledTime.Value,
		HostAddresses: e.Value.Reported.HostAddresses,
	}
}

func (node *Node) Reported() apigen.NodeReported {
	return apigen.NodeReported{Identifier: node.Identifier, UnderlayAddress: node.UnderlayAddress, WgPublicKey: node.WGPublicKey, HostAddresses: node.HostAddresses}
}

func enrollmentRequestedAt(t apigen.Maybe[time.Time]) int64 {
	if !t.Present {
		return 0
	}
	return t.Value.UnixMilli()
}

// LiveState is what the rules of a deployment read of the cluster: the
// deployments that are not deleted, the nodes that are members and the
// instances that are not final.
type LiveState struct {
	Scheduled   map[uint64]*apigen.InstanceState
	Deployments map[uint64]*apigen.DeploymentRecord
	Nodes       map[uint64]*Node
}

func ReadLiveState(ctx context.Context, q *pq.Queries) (LiveState, error) {
	live := LiveState{
		Scheduled:   map[uint64]*apigen.InstanceState{},
		Deployments: map[uint64]*apigen.DeploymentRecord{},
		Nodes:       map[uint64]*Node{},
	}
	deployments, err := q.ListActiveDeployments(ctx)
	if err != nil {
		return LiveState{}, err
	}
	for _, record := range deployments {
		live.Deployments[record.Deployment.ID] = record
	}
	nodes, err := q.ListNodeRows(ctx, pq.MemberNodeStatuses)
	if err != nil {
		return LiveState{}, err
	}
	for _, row := range nodes {
		node := NodeOf(row)
		live.Nodes[node.ID] = node
	}
	states, err := q.ListLiveInstanceStates(ctx)
	if err != nil {
		return LiveState{}, err
	}
	for i := range states {
		live.Scheduled[states[i].Instance.ID] = &states[i]
	}
	return live, nil
}
