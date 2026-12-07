package statetest

import (
	"context"
	"crypto/sha256"
	"encoding/base64"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq/pqtest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// withMachine gives what a node states of itself the architecture, the
// capacity and the agent of a machine of a test, where it states none.
func withMachine(reported *apigen.NodeReported) {
	if !reported.Architecture.Present {
		reported.Architecture = apigen.Some(pqtest.Architecture)
	}
	if !reported.Capacity.Present {
		reported.Capacity = apigen.Some(pqtest.Capacity())
	}
	if !reported.Agent.Present {
		reported.Agent = apigen.Some(pqtest.Release())
	}
}

// Software is the software a test states for a member: the release of the
// primary of a test cluster, with its hash, for the agent and the proxy.
func Software() apigen.NodeSoftware {
	r := pqtest.Release()
	release := apigen.SoftwareRelease{Version: r.Version, Sha256: apigen.Some(r.Sha256)}
	return apigen.NodeSoftware{Agent: release, Net: release}
}

// LinkKey is the key a helper gives the invite of an id that states none.
func LinkKey(id uint64) string { return fmt.Sprintf("the-key-of-the-test-invite-%020d", id) }

// NodeInvite writes a node invite as the primary and returns its id.
func NodeInvite(s *state.Engine, invite apigen.NodeInvite) uint64 {
	ctx := context.Background()
	var id uint64
	err := state.Write(s, s.Self(), func(q *pq.Queries, b *state.Block) error {
		var err error
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE); err != nil {
			return err
		}
		if invite.LinkKey == "" {
			invite.LinkKey = LinkKey(id)
		}
		b.Apply(ctx, pq.NodeInviteMutation(pq.Create, id, invite))
		return nil
	})
	if err != nil {
		panic(fmt.Sprintf("node invite: %v", err))
	}
	return id
}

// WGKeyOf is a WireGuard public key in its canonical encoding, the same for
// the same seed.
func WGKeyOf(seed string) string {
	sum := sha256.Sum256([]byte(seed))
	return base64.StdEncoding.EncodeToString(sum[:])
}

// EnrollmentNode is the node of a request for enrolment in its normal form,
// as the invite states it. A node that reports no WireGuard key, no
// architecture or no capacity is given those of a machine of a test.
func EnrollmentNode(invite uint64, reported apigen.NodeReported) apigen.Node {
	if reported.WgPublicKey == "" {
		reported.WgPublicKey = WGKeyOf(reported.Identifier)
	}
	withMachine(&reported)
	reported.HostAddresses = apigen.CanonicalAddresses(reported.HostAddresses)
	return apigen.Node{
		Status:   apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED,
		Operator: apigen.NodeOperator{Name: reported.Identifier, Roles: []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_SECONDARY}},
		Reported: reported,
		Invite:   apigen.Some(invite),
	}
}

// EnrollmentOperation is the request for enrolment of the node, as the
// invite authors it.
func EnrollmentOperation(invite uint64, node apigen.Node) state.Operation {
	return state.Operation{
		Author:    apigen.NodeInviteAuthor(invite),
		Group:     apigen.OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST,
		Mutations: []apigen.Mutation{apigen.NodeEnrollmentMutationOf(node)},
	}
}

// RequestEnrollmentBy submits the request for enrolment of a machine with
// the invite and returns the id of its node and the block of the request.
func RequestEnrollmentBy(s *state.Engine, invite uint64, reported apigen.NodeReported) (nodeID uint64, blockSeq int64, err error) {
	receipt, err := s.Submit(context.Background(), EnrollmentOperation(invite, EnrollmentNode(invite, reported))).Wait(context.Background())
	if err != nil {
		return 0, 0, err
	}
	return receipt.Applied[0].Mutation.EntityID(), receipt.BlockSeq, nil
}

// RequestEnrollment submits the request for enrolment of a machine with an
// invite that has no limit, which it makes when the cluster has none.
func RequestEnrollment(s *state.Engine, reported apigen.NodeReported) (nodeID uint64, blockSeq int64, err error) {
	rows, err := s.Queries().ListNodeInvites(context.Background())
	if err != nil {
		return 0, 0, err
	}
	var invite uint64
	for _, r := range rows {
		if !r.Invite.RevokedAt.Present && !r.Invite.MaxUses.Present && !r.Invite.ExpiresAt.Present {
			invite = r.Invite.ID
			break
		}
	}
	if invite == 0 {
		invite = NodeInvite(s, apigen.NodeInvite{Label: "test"})
	}
	return RequestEnrollmentBy(s, invite, reported)
}

// NodeUpdate is the update of the node as a user states it: the node as the
// state holds it, with what change makes of it, at the next version.
func NodeUpdate(s *state.Engine, id uint64, change func(*apigen.Node)) apigen.Mutation {
	row, err := s.Queries().GetNodeRowByID(context.Background(), id)
	if err != nil {
		panic(fmt.Sprintf("the node %d: %v", id, err))
	}
	e, err := apigen.DecodeCoreEntity((&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &row.Event.Value}}).EncodeUnchecked())
	if err != nil {
		panic(err)
	}
	change(e.Value.Node)
	m := apigen.UpdateMutationOf(apigen.CoreEntityType_CORE_ENTITY_NODE, id, *e)
	m.Header.Version = row.Event.Meta.Authorship.Version + 1
	return m
}

// Accepted is the accept of the request for enrolment of the node: the node
// as a member under name, enrolled at the time of the call, that runs the
// software of a test.
func Accepted(s *state.Engine, id uint64, name string) apigen.Mutation {
	return NodeUpdate(s, id, func(n *apigen.Node) {
		n.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL
		n.Operator.Name = name
		n.Operator.EnrolledTime = apigen.Some(time.UnixMilli(time.Now().UnixMilli()))
		n.Software = apigen.Some(Software())
	})
}

// Rejected is the reject of the request for enrolment of the node.
func Rejected(s *state.Engine, id uint64) apigen.Mutation {
	return NodeUpdate(s, id, func(n *apigen.Node) {
		n.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED
	})
}

// WriteEntities submits the mutations as one write of the group of entity
// writes, as author.
func WriteEntities(s *state.Engine, author apigen.Author, ms ...apigen.Mutation) (*state.Receipt, error) {
	ctx := context.Background()
	return s.Submit(ctx, state.Operation{Author: author, Group: apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES, Mutations: ms}).Wait(ctx)
}

// AcceptEnrollment submits the accept of the request of the node under
// name, as author.
func AcceptEnrollment(s *state.Engine, author apigen.Author, id uint64, name string) (*state.Receipt, error) {
	return WriteEntities(s, author, Accepted(s, id, name))
}

// RejectEnrollment submits the reject of the request of the node, as
// author.
func RejectEnrollment(s *state.Engine, author apigen.Author, id uint64) (*state.Receipt, error) {
	return WriteEntities(s, author, Rejected(s, id))
}

// Evicted is the eviction of the node.
func Evicted(s *state.Engine, id uint64) apigen.Mutation {
	return NodeUpdate(s, id, func(n *apigen.Node) { n.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED })
}

// EvictNode submits the eviction of the node, as author.
func EvictNode(s *state.Engine, author apigen.Author, id uint64) (*state.Receipt, error) {
	return WriteEntities(s, author, Evicted(s, id))
}

// NodeReport is the report of the node: the node as the state holds it,
// with what change makes of what it states of itself, at the next version.
func NodeReport(s *state.Engine, id uint64, change func(*apigen.NodeReported)) apigen.Mutation {
	m := NodeUpdate(s, id, func(n *apigen.Node) { change(&n.Reported) })
	return apigen.NodeReportMutationOf(m.Header.Version, *m.Entity().Value.Node)
}

// ReportNode submits the report of the node, authored by the node.
func ReportNode(s *state.Engine, id uint64, change func(*apigen.NodeReported)) (*state.Receipt, error) {
	ctx := context.Background()
	op := state.Operation{Author: apigen.NodeAuthor(id), Group: apigen.OperationGroup_OPERATION_GROUP_NODE_REPORT, Mutations: []apigen.Mutation{NodeReport(s, id, change)}}
	return s.Submit(ctx, op).Wait(ctx)
}

// StateNodeStatus submits a version of the status a node states of its
// reconciliation, authored by the node.
func StateNodeStatus(s *state.Engine, id uint64, version uint32, status apigen.NodeReportedStatus) (*state.Receipt, error) {
	ctx := context.Background()
	status.NodeID = id
	op := state.Operation{Author: apigen.NodeAuthor(id), Group: apigen.OperationGroup_OPERATION_GROUP_NODE_STATUS, Mutations: []apigen.Mutation{apigen.NodeReportedStatusMutationOf(version, status)}}
	return s.Submit(ctx, op).Wait(ctx)
}
