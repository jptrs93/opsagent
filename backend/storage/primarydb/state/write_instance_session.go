package state

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var (
	// ErrInstanceSessionShape refuses a write of the group that is not one
	// create of an instance session.
	ErrInstanceSessionShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_INSTANCE_SESSION_SHAPE, errors.New("the write is not one create of an instance session"))
	// ErrInstanceSessionAccount refuses a session that states another node
	// than its author, or another service account than the one the version
	// of the deployment its instance runs names.
	ErrInstanceSessionAccount = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_INSTANCE_SESSION_ACCOUNT, errors.New("the session does not state the node of its author and the service account its instance runs as"))
)

// InstanceAccount is the service account an instance runs as on a node: the
// one that the version of the deployment the instance runs names. It is
// none when the node does not hold the instance, when the instance is
// final, and when that version names no account or one that does not
// exist.
func InstanceAccount(ctx context.Context, q *pq.Queries, instanceID, nodeID uint64) (uint64, bool, error) {
	inst, err := q.GetInstance(ctx, instanceID)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, false, nil
	}
	if err != nil {
		return 0, false, err
	}
	if inst.Value.NodeID != nodeID || inst.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		return 0, false, nil
	}
	record, err := q.GetDeploymentVersion(ctx, inst.Value.Deployment.DeploymentID, inst.Value.Deployment.Version)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, false, nil
	}
	if err != nil {
		return 0, false, err
	}
	account := record.Deployment.Spec.ServiceAccount
	if !account.Present {
		return 0, false, nil
	}
	if _, err := q.GetServiceAccount(ctx, account.Value); errors.Is(err, sql.ErrNoRows) {
		return 0, false, nil
	} else if err != nil {
		return 0, false, err
	}
	return account.Value, true, nil
}

// instanceSession is the pathway of the operation group of the session of
// an instance. The write is one create of an instance session, which a node
// states for an instance it runs: the session names that node, the instance
// and the service account the instance runs as (InstanceAccount), and it
// holds the hash of a secret the container made. The engine gives the
// session its id.
func (s *Engine) instanceSession(op Operation) (pathway, error) {
	if len(op.Mutations) == 0 {
		return nil, refused(malformed(apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS))
	}
	m := &op.Mutations[0]
	c := &Change{Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
	if len(op.Mutations) != 1 || c.Type != instanceSessionT || c.Kind != pq.Create {
		return nil, c.refuse(ErrInstanceSessionShape)
	}
	if c.ID != 0 || c.Version != 1 {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
	}
	if c.After == nil || c.After.Value.InstanceSession == nil || c.After.Value.InstanceSession.ID != 0 {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
	}
	if err := valueRefusal(c); err != nil {
		return nil, err
	}
	stated := *c.After.Value.InstanceSession
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		if op.Author.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		account, ok, err := InstanceAccount(ctx, q, stated.InstanceID, op.Author.ID)
		if err != nil {
			return nil, err
		}
		if !ok {
			return nil, c.refuse(apigen.NoAccess(create, kServiceAccount, ErrNotOfNode))
		}
		if stated.NodeID != op.Author.ID || stated.ServiceAccountID != account {
			return nil, c.refuse(ErrInstanceSessionAccount)
		}
		id, err := q.PeekEntityID(ctx, instanceSessionT)
		if err != nil {
			return nil, err
		}
		return b.Apply(ctx, pq.InstanceSessionMutation(pq.Create, id, stated)), nil
	}, nil
}
