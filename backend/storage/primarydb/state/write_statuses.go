package state

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const instanceStatusT = apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS

var (
	// ErrNotOfNode refuses a write of a node that names what is not the
	// node's: an instance another node runs, or one that is finalised or
	// does not exist.
	ErrNotOfNode = fmt.Errorf("%w: the write names what the node does not hold", ErrDenied)
	// ErrStatusOrder refuses a write whose versions of the status of one
	// instance do not follow each other.
	ErrStatusOrder = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_STATUS_VERSIONS_NOT_IN_ORDER, errors.New("the versions of the status of an instance do not follow each other"))
)

// nodeAccess is what a node may write. It is a function of the state and of
// no grant: a node writes the status of an instance it runs.
type nodeAccess struct {
	ctx  context.Context
	q    *pq.Queries
	node uint64
}

// nodeAccessOf is the access of an operation that a node alone writes. An
// author that is not a node holds none of it. The node of the primary holds
// what any other node holds.
func nodeAccessOf(ctx context.Context, q *pq.Queries, author apigen.Author) (nodeAccess, error) {
	if author.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE {
		return nodeAccess{}, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
	}
	return nodeAccess{ctx: ctx, q: q, node: author.ID}, nil
}

// Runs reports whether the node runs the instance: the instance is placed
// on the node and is not finalised.
func (a nodeAccess) Runs(instanceID uint64) (bool, error) {
	inst, err := a.q.GetInstance(a.ctx, instanceID)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return inst.Value.NodeID == a.node && inst.Value.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED, nil
}

// instanceStatuses is the pathway of the operation group of instance
// statuses: the statuses a node states of instances it runs. A mutation is
// one version of the status of an instance, a create for the first version
// and an update for a later one, and the write states the versions of one
// instance in order. The engine refuses the write whole when the node does
// not run an instance it names, and when the first version the write states
// of an instance is not the one after the version the state holds.
func (s *Engine) instanceStatuses(op Operation) (pathway, error) {
	if len(op.Mutations) == 0 {
		return nil, refused(malformed(apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS))
	}
	changes := make([]*Change, 0, len(op.Mutations))
	last := map[uint64]uint32{}
	for i := range op.Mutations {
		m := &op.Mutations[i]
		c := &Change{Index: i, Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
		if c.Type != instanceStatusT || c.Kind != pq.Create && c.Kind != pq.Update {
			return nil, c.refuse(ErrNotWritable)
		}
		if c.ID == 0 || c.Version == 0 || (c.Kind == pq.Create) != (c.Version == 1) {
			return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
		}
		if c.After == nil || c.After.Value.InstanceStatus == nil || c.After.Value.InstanceStatus.InstanceID != c.ID {
			return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
		}
		if before, stated := last[c.ID]; stated && c.Version != before+1 {
			return nil, c.refuse(ErrStatusOrder)
		}
		last[c.ID] = c.Version
		changes = append(changes, c)
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		access, err := nodeAccessOf(ctx, q, op.Author)
		if err != nil {
			return nil, err
		}
		refusal := &OperationError{}
		seen := map[uint64]bool{}
		for _, c := range changes {
			if seen[c.ID] {
				continue
			}
			seen[c.ID] = true
			runs, err := access.Runs(c.ID)
			if err != nil {
				return nil, err
			}
			if !runs {
				refusal.Refusals = append(refusal.Refusals, c.refuse(apigen.NoAccess(op.Mutations[c.Index].Verb(), apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrNotOfNode)).Refusals...)
			}
		}
		if len(refusal.Refusals) > 0 {
			return nil, refusal
		}
		clear(seen)
		for _, c := range changes {
			if seen[c.ID] {
				continue
			}
			seen[c.ID] = true
			held, err := q.StatusVersion(ctx, instanceStatusT, c.ID)
			if err != nil {
				return nil, err
			}
			if c.Version != held+1 {
				refusal.Refusals = append(refusal.Refusals, c.refuse(ErrVersion).Refusals...)
			}
		}
		if len(refusal.Refusals) > 0 {
			return nil, refusal
		}
		ms := make([]pq.Mutation, 0, len(changes))
		for _, c := range changes {
			ms = append(ms, pq.InstanceStatusMutation(c.Version, pq.CanonicalInstanceStatus(c.After.Value.InstanceStatus)))
		}
		return b.Apply(ctx, ms...), nil
	}, nil
}
