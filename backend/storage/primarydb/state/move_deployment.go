package state

import (
	"context"
	"database/sql"
	"errors"
	"maps"

	"github.com/jptrs93/opsagent/backend/lib/deployrules"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/netpolicy"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// MoveRequest is the move of a deployment. Deployments and Policies are the
// referrers the write of the move stated.
type MoveRequest struct {
	DeploymentID uint64
	SpaceID      uint64
	Deployments  []apigen.DeploymentExpectedBlockSeq
	Policies     []apigen.NetworkPolicyExpectedBlockSeq
	Preview      bool
	// Stated is the move as a write stated it.
	Stated *Stated
}

func refusalOf(err error, entities ...apigen.EntityRef) (Refusal, error) {
	var apiErr apigen.ApiErr
	if !errors.As(err, &apiErr) {
		return Refusal{}, err
	}
	return Refusal{Err: err, Entities: entities}, nil
}

func deploymentRef(id uint64) apigen.EntityRef {
	return apigen.EntityRef{EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: id}
}

func policyRef(id uint64) apigen.EntityRef {
	return apigen.EntityRef{EntityType: apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, EntityID: id}
}

func liveRecords(live LiveState) []*apigen.DeploymentRecord {
	out := make([]*apigen.DeploymentRecord, 0, len(live.Deployments))
	for _, record := range live.Deployments {
		out = append(out, record)
	}
	return out
}

func canMoveDeployment(live LiveState, cfg *apigen.DeploymentRecord) bool {
	if cfg.WorkloadRunning() {
		return false
	}
	for _, entry := range live.Scheduled {
		if entry.Instance.Deployment.DeploymentID != cfg.Deployment.ID {
			continue
		}
		if entry.Status.Value.Runner.Value.Status != apigen.RunningStatus_RUNNING_STATUS_STOPPED {
			return false
		}
	}
	return true
}

// validateRewrittenReferrers validates each deployment a value move rewrites
// as the update it is, with the clone read from staged in place of a row.
func (v *View) validateRewrittenReferrers(staged StagedClone, referrers []*apigen.DeploymentRecord) ([]Refusal, error) {
	ctx, q := v.ctx, v.q
	live, err := ReadLiveState(ctx, q)
	if err != nil {
		return nil, err
	}
	reservations, err := v.reservations()
	if err != nil {
		return nil, err
	}
	var out []Refusal
	var outside []*apigen.DeploymentRecord
	for _, record := range referrers {
		if refOutsideSpace(staged.SpaceID, record.Deployment.SpaceID) {
			outside = append(outside, record)
			continue
		}
		if err := validateDeploymentUpdate(ctx, q, live, reservations, record, 0, &staged); err != nil {
			refusal, err := refusalOf(err, deploymentRef(record.Deployment.ID))
			if err != nil {
				return nil, err
			}
			out = append(out, refusal)
		}
	}
	if len(outside) > 0 {
		out = append(out, outOfReach(referenceOf(staged.Type), staged.ID, outside)...)
	}
	return out, nil
}

func checkExpectedPolicies(policies []*pq.NetworkPolicyEvent, expected []apigen.NetworkPolicyExpectedBlockSeq) []Refusal {
	actual := make(map[uint64]int64, len(policies))
	for _, policy := range policies {
		actual[policy.NetworkPolicyID] = policy.Meta.BlockSeq()
	}
	want := make(map[uint64]int64, len(expected))
	listed := make([]uint64, 0, len(expected))
	for _, item := range expected {
		listed = append(listed, item.NetworkPolicyID)
		if _, dup := want[item.NetworkPolicyID]; !dup {
			want[item.NetworkPolicyID] = item.ExpectedBlockSeq
		}
	}
	return CheckExpected(apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, actual, want, listed, deployrules.InvalidReferencingPoliciesErr, deployrules.ReferencingPoliciesChangedErr)
}

// deploymentMove is the pathway of the group that moves a stopped
// deployment to another space as a clone under a new id.
func (s *Engine) deploymentMove(op Operation) (pathway, error) {
	stated, err := readMove(deploymentT, op.Mutations)
	if err != nil {
		return nil, err
	}
	req := MoveRequest{
		DeploymentID: stated.sourceID, SpaceID: stated.clone.Value.Deployment.SpaceID,
		Deployments: stated.deployments, Policies: stated.policies,
		Stated: statedAs(op.Mutations, DeploymentReference),
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		plan, err := s.moveDeployment(ctx, q, b, op.Author, req)
		if err != nil {
			return nil, err
		}
		return plan.Applied, nil
	}, nil
}

// moveDeployment moves a stopped deployment to another space in one event:
// a clone under a new id that holds the source's volume, the rewrite of
// every deployment and network policy that names the source, and the delete
// of the source. It runs under the lock. A preview runs the same steps and
// stops before the apply. The id of the clone is read and not taken, so a
// preview and a refusal take no id.
func (s *Engine) moveDeployment(ctx context.Context, q *pq.Queries, b *Block, author apigen.Author, req MoveRequest) (*MovePlan, error) {
	plan := &MovePlan{}
	v := &View{ctx: ctx, q: q, e: s, trees: s.trees, changes: map[laws.Holder]*Change{}}
	access, err := s.accessOf(v, author)
	if err != nil {
		return nil, err
	}
	reservations, err := v.reservations()
	if err != nil {
		return nil, err
	}
	{
		live, err := ReadLiveState(ctx, q)
		if err != nil {
			return nil, err
		}
		source := live.Deployments[req.DeploymentID]
		if source == nil || source.Deleted || !access.Can(view, kDeployment, source.Deployment.SpaceID, source.Deployment.ID) {
			return nil, DeploymentReference.notFound()
		}
		if !req.Preview && req.SpaceID == laws.SystemSpaceID {
			return nil, apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_MOVE_TO_SYSTEM_SPACE, deployrules.MoveSystemSpaceErr)
		}
		refuse := func(err error, entities ...apigen.EntityRef) error {
			refusal, err := refusalOf(err, entities...)
			if err != nil {
				return err
			}
			plan.Refusals = append(plan.Refusals, refusal)
			return nil
		}
		var referrers []*apigen.DeploymentRecord
		var policies []*pq.NetworkPolicyEvent
		// left is the state the move would leave. It is nil until the
		// clone has its id, and the permission on a policy is read against
		// the policy as it is until then.
		var left *View
		// finish puts the refusals of the permissions before the others and
		// ends a preview and a refused move.
		finish := func() (*MovePlan, error) {
			var denied []uint64
			for _, prev := range policies {
				updatable := networkPolicyHeld(v, access, &prev.Value) == nil
				if updatable && left != nil {
					next := netpolicy.RewriteDeployment(prev.Value, source.Deployment.ID, plan.CloneID)
					updatable = movedPolicyUpdatable(v, left, access, &prev.Value, &next)
				}
				if !updatable {
					denied = append(denied, prev.NetworkPolicyID)
				}
			}
			subject := moved{kind: kDeployment, id: source.Deployment.ID, spaceID: source.Deployment.SpaceID, destSpace: req.SpaceID, spec: &source.Deployment.Spec}
			plan.Refusals = append(moveAccessRefusals(access, subject, referrers, denied), plan.Refusals...)
			if req.Preview {
				return plan, nil
			}
			if len(plan.Refusals) > 0 {
				return nil, &OperationError{Refusals: plan.Refusals}
			}
			return nil, nil
		}
		early := func(err error) (*MovePlan, error) {
			plan.Refusals = append(plan.Refusals, Refusal{Err: err})
			return finish()
		}

		referrers = Referrers(liveRecords(live), DeploymentReference, source.Deployment.ID)
		plan.Deployments = ExpectedSeqs(referrers)
		rows, err := q.ListNetworkPolicies(ctx)
		if err != nil {
			return nil, err
		}
		for _, row := range rows {
			if netpolicy.NamesDeployment(&row.Value, source.Deployment.ID) {
				policies = append(policies, row)
				plan.Policies = append(plan.Policies, apigen.NetworkPolicyExpectedBlockSeq{NetworkPolicyID: row.NetworkPolicyID, ExpectedBlockSeq: row.Meta.BlockSeq()})
			}
		}
		if !req.Preview {
			plan.Refusals = append(plan.Refusals, CheckExpectedDeployments(referrers, req.Deployments)...)
			plan.Refusals = append(plan.Refusals, checkExpectedPolicies(policies, req.Policies)...)
		}

		switch {
		case req.SpaceID < 1 || req.SpaceID > uint64(network.MaxSpaceID):
			return early(apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_MOVE_TO_SYSTEM_SPACE, deployrules.MoveSystemSpaceErr))
		case req.SpaceID == source.Deployment.SpaceID:
			return early(apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_MOVE_SAME_SPACE, MoveSameSpaceErr))
		}
		if _, err := q.GetSpace(ctx, req.SpaceID); errors.Is(err, sql.ErrNoRows) {
			return early(apigen.NoAccess(view, kSpace, MoveSpaceNotFoundErr))
		} else if err != nil {
			return nil, err
		}
		if !canMoveDeployment(live, source) {
			plan.Refusals = append(plan.Refusals, againstMove(apigen.GroupRule_GROUP_RULE_MOVE_NOT_STOPPED, deployrules.MoveNotStoppedErr))
		}

		def, err := apigen.DecodeDeployment(source.Deployment.Encode())
		if err != nil {
			return nil, err
		}
		def.DropRemovedFields()
		def.SpaceID = req.SpaceID
		def.VolumeID = apigen.Some(source.Deployment.ResolvedVolumeID())
		cloneID, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
		if err != nil {
			return nil, err
		}
		plan.CloneID = cloneID
		def.ID = cloneID
		clone := &apigen.DeploymentRecord{Deployment: *def, Metadata: apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 1}}}
		without := live
		without.Deployments = maps.Clone(live.Deployments)
		delete(without.Deployments, source.Deployment.ID)
		checks := append([]func() error{func() error { return deployrules.ValidateDeployment(&clone.Deployment) }}, deploymentCreateChecks(ctx, q, without, reservations, clone)...)
		checks = append(checks, func() error {
			return validateVolumeHolder(without, cloneID, clone.Deployment.ResolvedVolumeID())
		})
		for _, check := range checks {
			if err := check(); err != nil {
				if err := refuse(err); err != nil {
					return nil, err
				}
			}
		}
		staged := without
		staged.Deployments = maps.Clone(without.Deployments)
		staged.Deployments[cloneID] = clone
		left = v.leaving(source.Deployment.ID, &clone.Deployment)

		ms := []pq.Mutation{pq.CloneMutation(pq.DeploymentMutation(pq.Create, &clone.Deployment), source.Deployment.ID)}
		var outside []*apigen.DeploymentRecord
		for _, prev := range referrers {
			if req.SpaceID != prev.Deployment.SpaceID && req.SpaceID != laws.DefaultSpaceID {
				outside = append(outside, prev)
				continue
			}
			record, err := RewriteReferrer(prev, DeploymentReference, source.Deployment.ID, ReferenceTarget{ID: cloneID, SpaceID: req.SpaceID})
			if err != nil {
				return nil, err
			}
			if err := validateDeploymentUpdate(ctx, q, staged, reservations, record, 0, nil); err != nil {
				if err := refuse(err, deploymentRef(prev.Deployment.ID)); err != nil {
					return nil, err
				}
			}
			ms = append(ms, pq.DeploymentMutation(pq.Update, &record.Deployment))
		}
		if len(outside) > 0 {
			plan.Refusals = append(plan.Refusals, outOfReach(DeploymentReference, source.Deployment.ID, outside)...)
		}

		spaces := map[uint64]struct{}{}
		spaceRows, err := q.ListSpaces(ctx)
		if err != nil {
			return nil, err
		}
		for _, space := range spaceRows {
			spaces[space.ID] = struct{}{}
		}
		peerSpace := func(peer *apigen.NetworkPolicyPeer) (uint64, bool) {
			switch target := peer.Target.Value; {
			case target.Space != nil:
				_, ok := spaces[target.Space.SpaceID]
				return target.Space.SpaceID, ok
			case target.Deployment != nil:
				if record := staged.Deployments[target.Deployment.DeploymentID]; record != nil && !record.Deleted {
					return record.Deployment.SpaceID, true
				}
			}
			return 0, false
		}
		for _, prev := range policies {
			next := netpolicy.RewriteDeployment(prev.Value, source.Deployment.ID, cloneID)
			if _, _, err := netpolicy.ValidateContent(&next, peerSpace); err != nil {
				if err := refuse(err, policyRef(prev.NetworkPolicyID)); err != nil {
					return nil, err
				}
			}
			ms = append(ms, networkPolicyUpdate(prev, next))
		}

		if plan, err := finish(); plan != nil || err != nil {
			return plan, err
		}
		plan.Clone = ms[0]
		ms = append(ms, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, source.Deployment.ID))
		if req.Stated != nil {
			if err := req.Stated.Check(ctx, q, cloneID, ms); err != nil {
				return nil, err
			}
		}
		plan.Applied = b.Apply(ctx, ms...)
		return plan, nil
	}
}

func networkPolicyUpdate(prev *pq.NetworkPolicyEvent, policy apigen.NetworkPolicy) pq.Mutation {
	policy.ID = prev.NetworkPolicyID
	return (&pq.NetworkPolicyEvent{NetworkPolicyID: prev.NetworkPolicyID, Value: policy}).Mutation(pq.Update)
}
