package state

import (
	"bytes"
	"cmp"
	"context"
	"database/sql"
	"errors"
	"fmt"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var (
	ErrNodeNotFound = errors.New("node not found")
	// ErrNodeHasDeployments refuses the eviction of a node that a
	// deployment of a user is placed on.
	ErrNodeHasDeployments = errors.New("deployments of a user are placed on the node")
)

const nodeEvicted = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED

const kNode = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE

// A node is made by an enrolment and written by the node and the primary. A
// write of a user changes its name, answers its request for enrolment, moves
// a member between normal and draining, and evicts a member. Every other
// field is fixed for it. The answer to a request needs node:create, as a node
// it makes a member is a node the cluster did not hold, and an eviction needs
// node:delete. A node is evicted once no deployment of a user is placed on
// it; what it held beside them leaves with it (nodeEvicted).
func nodeType() *Type {
	return &Type{
		Kinds: []apigen.MutationKind{pq.Update},
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.Node == nil {
				return 0, false
			}
			return e.Value.Node.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetNodeRowByID(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &row.Event.Value}}, nil
		},
		Authorize: func(_ *View, a Access, c *Change) error {
			if c.Before == nil || !a.NodeVisible(c.ID) {
				return apigen.NoAccess(view, kNode, ErrNodeNotFound)
			}
			verb := update
			switch before, after := c.Before.Value.Node.Status, c.After.Value.Node.Status; {
			case before == nodeEnrollmentRequested && after != nodeEnrollmentRequested:
				verb = create
			case before != nodeEvicted && after == nodeEvicted:
				verb = remove
			}
			if !a.Can(verb, kNode, 0, c.ID) {
				return apigen.NoAccess(verb, kNode, ErrDenied)
			}
			before, after := c.Before.Value.Node.Software, c.After.Value.Node.Software
			if (before.Present != after.Present || !bytes.Equal(before.Value.Encode(), after.Value.Encode())) && !a.Can(apigen.AuthzVerb_AUTHZ_VERB_UPGRADE, kNode, 0, c.ID) {
				return apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UPGRADE, kNode, ErrDenied, apigen.At{}.F(8))
			}
			if profileChanged(c) && !a.Can(update, kCluster, 0, 0) {
				return apigen.NoAccess(update, kCluster, ErrDenied, apigen.At{}.F(9))
			}
			return nil
		},
		Context: func(v *View, c *Change) error {
			if !evicts(c) {
				return nil
			}
			var held []apigen.EntityRef
			for id, record := range v.live().Deployments {
				if record.Deployment.PlacementNodeID() == c.ID {
					held = append(held, apigen.EntityRef{EntityType: deploymentT, EntityID: id})
				}
			}
			if len(held) == 0 {
				return nil
			}
			slices.SortFunc(held, func(a, b apigen.EntityRef) int { return cmp.Compare(a.EntityID, b.EntityID) })
			refusal := c.refuse(apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_HAS_DEPLOYMENTS, ErrNodeHasDeployments))
			refusal.Refusals[0].Entities = held
			return refusal
		},
	}
}

// evicts reports whether the change moves a node to evicted.
func evicts(c *Change) bool {
	return c.Type == nodeT && c.Before != nil && c.After != nil &&
		c.Before.Value.Node.Status != nodeEvicted && c.After.Value.Node.Status == nodeEvicted
}

// nodeEvicted is the rule of the primary on the nodes an operation evicted:
// what a node held leaves with it. Each instance on it is finalised with a
// closing status, its own status is
// closed, its secret keyslots are deleted, its chunk records are released,
// and the ACME attempts that wait for it are settled. It runs in the events
// of the primary, after the events of the operation and before the
// scheduler, which looks at every deployment it touched.
func (s *Engine) nodeEvicted(ctx context.Context, q *pq.Queries, b *Block) {
	for _, c := range b.changes {
		if !evicts(c) {
			continue
		}
		if err := s.evict(ctx, q, b, c.ID); err != nil {
			s.fatal(ctx, fmt.Errorf("the eviction of the node %d: %w", c.ID, err))
		}
	}
}

func (s *Engine) evict(ctx context.Context, q *pq.Queries, b *Block, nodeID uint64) error {
	var ms []pq.Mutation
	instances, err := q.ListNonFinalInstances(ctx)
	if err != nil {
		return err
	}
	for _, event := range instances {
		inst := event.Value
		if inst.NodeID != nodeID {
			continue
		}
		b.Schedule(inst.Deployment.DeploymentID)
		finalised := inst
		finalised.Ending = apigen.InstanceEnding_INSTANCE_ENDING_NODE_EVICTED
		if inst.State == apigen.InstanceTarget_INSTANCE_TARGET_PENDING {
			finalised.Ending = apigen.InstanceEnding_INSTANCE_ENDING_NEVER_PLACED
		}
		finalised.State = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
		finalised.PendingResource = 0
		ms = append(ms, pq.InstanceMutation(pq.Update, &finalised))
		previous, err := q.GetLatestInstanceStatus(ctx, inst.ID)
		if errors.Is(err, sql.ErrNoRows) {
			continue
		}
		if err != nil {
			return err
		}
		closing := &apigen.InstanceStatus{InstanceID: inst.ID, UpdatedAt: previous.UpdatedAt}
		closing.BumpUpdatedAt()
		write, err := q.NextInstanceStatus(ctx, closing)
		if err != nil {
			return err
		}
		ms = append(ms, write)
	}
	previous, err := q.LatestNodeObservedStatus(ctx, nodeID)
	if err != nil {
		return err
	}
	closing := &apigen.NodeObservedStatus{NodeID: nodeID, UpdatedAt: previous.UpdatedAt}
	closing.BumpUpdatedAt()
	status, err := q.NextNodeObservedStatus(ctx, closing)
	if err != nil {
		return err
	}
	ms = append(ms, status)
	keyslots, err := q.NodeSecretKeyslotDeletes(ctx, nodeID)
	if err != nil {
		return err
	}
	chunks, err := q.NodeChunkReleases(ctx, nodeID)
	if err != nil {
		return err
	}
	b.Apply(ctx, append(append(ms, keyslots...), chunks...)...)
	NodeDisconnected(ctx, q, b, nodeID)
	return nil
}

// NodeDisconnected settles the open ACME attempts that name a node that is
// no longer connected: an attempt whose initiator it is fails, and an
// attempt that waited for its ready report alone becomes ready. The write of
// the disconnect, and the eviction, call it after that write. Nothing in it
// refuses a write, and a storage failure stops the process.
func NodeDisconnected(ctx context.Context, q *pq.Queries, b *Block, nodeID uint64) {
	open, err := q.OpenAcmeIssuanceAttempts(ctx)
	if err != nil {
		panic(err)
	}
	var writes []apigen.AcmeIssuanceAttempt
	for _, row := range open {
		attempt := row.Value
		switch {
		case attempt.Initiator == nodeID:
			attempt.State = acmeFailed
			attempt.Failure = apigen.Some(apigen.AcmeIssuanceFailure{Reason: "the initiator disconnected",
				RetryAfter: time.UnixMilli(b.Now().Add(apigen.AcmeRetryDelay(attempt.Attempt)).UnixMilli())})
		case attempt.State == acmeChallengePosted && slices.Contains(attempt.AnsweringNodes, nodeID) && ChallengeReady(ctx, q, &attempt):
			attempt.State = acmeChallengeReady
		default:
			continue
		}
		writes = append(writes, attempt)
	}
	for _, attempt := range writes {
		b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(pq.Update, attempt.ID, attempt))
	}
}
