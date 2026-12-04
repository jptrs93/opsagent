package deployments

import (
	"database/sql"
	"errors"
	"maps"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/networkpolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var SpaceFixedErr = apigen.NewApiErr("The space of a deployment cannot be changed. Use the move operation", "deployment_space_fixed", http.StatusBadRequest)
var MoveNotStoppedErr = apigen.NewApiErr("A deployment must be stopped before it is moved", "deployment_move_not_stopped", http.StatusConflict)
var MoveSystemSpaceErr = apigen.NewApiErr("A deployment cannot be moved into the system space", "deployment_move_system_space", http.StatusBadRequest)
var MoveSystemDeploymentErr = apigen.NewApiErr("A system deployment cannot be moved", "deployment_move_system", http.StatusBadRequest)
var InvalidReferencingPoliciesErr = apigen.NewApiErr("Referencing network policies must contain unique positive IDs", "invalid_referencing_network_policies", http.StatusBadRequest)
var ReferencingPoliciesChangedErr = apigen.NewApiErr("Referencing network policies changed; refresh and try again", "referencing_network_policies_changed", http.StatusConflict)

type MoveRequest struct {
	DeploymentID uint64
	SpaceID      uint64
	Deployments  []apigen.DeploymentExpectedBlockSeq
	Policies     []apigen.NetworkPolicyExpectedBlockSeq
	Preview      bool
	// Stated is the move as a write stated it.
	Stated *values.Stated
}

func refusalOf(err error, entities ...apigen.EntityRef) (values.Refusal, error) {
	var apiErr apigen.ApiErr
	if !errors.As(err, &apiErr) {
		return values.Refusal{}, err
	}
	return values.Refusal{Err: err, Entities: entities}, nil
}

func deploymentRef(id uint64) apigen.EntityRef {
	return apigen.EntityRef{EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: id}
}

func policyRef(id uint64) apigen.EntityRef {
	return apigen.EntityRef{EntityType: apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, EntityID: id}
}

func liveRecords(live nodes.LiveState) []*apigen.DeploymentRecord {
	out := make([]*apigen.DeploymentRecord, 0, len(live.Deployments))
	for _, record := range live.Deployments {
		out = append(out, record)
	}
	return out
}

func canMoveDeployment(live nodes.LiveState, cfg *apigen.DeploymentRecord) bool {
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

// ValidateRewrittenReferrers validates each deployment a value move rewrites
// as the update it is, with the clone read from staged in place of a row.
func (s *Service) ValidateRewrittenReferrers(ctx apigen.Context, q *pq.Queries, staged values.StagedClone, referrers []*apigen.DeploymentRecord) ([]values.Refusal, error) {
	live, err := nodes.ReadLiveState(ctx, q)
	if err != nil {
		return nil, err
	}
	var out []values.Refusal
	var outside []*apigen.DeploymentRecord
	for _, record := range referrers {
		if refOutsideSpace(staged.SpaceID, record.Deployment.SpaceID) {
			outside = append(outside, record)
			continue
		}
		if err := validateDeploymentUpdate(ctx, q, live, s.reservations(), record, 0, &staged); err != nil {
			refusal, err := refusalOf(err, deploymentRef(record.Deployment.ID))
			if err != nil {
				return nil, err
			}
			out = append(out, refusal)
		}
	}
	if len(outside) > 0 {
		out = append(out, values.Refusal{Err: values.MoveReferencesOutsideSpaceErr, Entities: values.DeploymentRefs(outside)})
	}
	return out, nil
}

func checkExpectedPolicies(policies []*pq.NetworkPolicyEvent, expected []apigen.NetworkPolicyExpectedBlockSeq) []values.Refusal {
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
	return values.CheckExpected(apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, actual, want, listed, InvalidReferencingPoliciesErr, ReferencingPoliciesChangedErr)
}

// Move moves a stopped deployment to another space in one commit: a clone
// under a new id that holds the source's volume, the rewrite of every
// deployment and network policy that names the source, and the delete of the
// source. A preview runs the same steps and stops before the apply. The id
// of the clone is read and not taken, so a preview and a refusal take no id.
func (s *Service) Move(ctx apigen.Context, req MoveRequest) (*values.MovePlan, error) {
	plan := &values.MovePlan{}
	err := state.Write(s.Store, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		*plan = values.MovePlan{}
		live, err := nodes.ReadLiveState(ctx, q)
		if err != nil {
			return err
		}
		source := live.Deployments[req.DeploymentID]
		if source == nil || source.Deleted {
			return NotFoundErr
		}
		refuse := func(err error, entities ...apigen.EntityRef) error {
			refusal, err := refusalOf(err, entities...)
			if err != nil {
				return err
			}
			plan.Refusals = append(plan.Refusals, refusal)
			return nil
		}
		finish := func() error {
			if req.Preview {
				return values.ErrMovePreview
			}
			return &values.MoveRefusedError{Refusals: plan.Refusals}
		}

		referrers := values.Referrers(liveRecords(live), values.DeploymentReference, source.Deployment.ID)
		plan.Deployments = values.ExpectedSeqs(referrers)
		rows, err := q.ListNetworkPolicies(ctx)
		if err != nil {
			return err
		}
		var policies []*pq.NetworkPolicyEvent
		for _, row := range rows {
			if networkpolicies.NamesDeployment(&row.Value, source.Deployment.ID) {
				policies = append(policies, row)
				plan.Policies = append(plan.Policies, apigen.NetworkPolicyExpectedBlockSeq{NetworkPolicyID: row.NetworkPolicyID, ExpectedBlockSeq: row.Meta.BlockSeq()})
			}
		}
		if !req.Preview {
			plan.Refusals = append(plan.Refusals, values.CheckExpectedDeployments(referrers, req.Deployments)...)
			plan.Refusals = append(plan.Refusals, checkExpectedPolicies(policies, req.Policies)...)
		}

		switch {
		case internaldeploy.IsInternalConfig(source) || source.Deployment.SpaceID == internaldeploy.SpaceID:
			plan.Refusals = append(plan.Refusals, values.Refusal{Err: MoveSystemDeploymentErr})
			return finish()
		case req.SpaceID < 1 || req.SpaceID > uint64(network.MaxSpaceID):
			plan.Refusals = append(plan.Refusals, values.Refusal{Err: MoveSystemSpaceErr})
			return finish()
		case req.SpaceID == source.Deployment.SpaceID:
			plan.Refusals = append(plan.Refusals, values.Refusal{Err: values.MoveSameSpaceErr})
			return finish()
		}
		if _, err := q.GetSpace(ctx, req.SpaceID); errors.Is(err, sql.ErrNoRows) {
			plan.Refusals = append(plan.Refusals, values.Refusal{Err: values.MoveSpaceNotFoundErr})
			return finish()
		} else if err != nil {
			return err
		}
		if !canMoveDeployment(live, source) {
			plan.Refusals = append(plan.Refusals, values.Refusal{Err: MoveNotStoppedErr})
		}

		def, err := apigen.DecodeDeployment(source.Deployment.Encode())
		if err != nil {
			return err
		}
		def.DropRemovedFields()
		def.SpaceID = req.SpaceID
		def.VolumeID = apigen.Some(source.Deployment.ResolvedVolumeID())
		cloneID, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
		if err != nil {
			return err
		}
		plan.CloneID = cloneID
		def.ID = cloneID
		clone := &apigen.DeploymentRecord{Deployment: *def, Metadata: apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 1}}}
		without := live
		without.Deployments = maps.Clone(live.Deployments)
		delete(without.Deployments, source.Deployment.ID)
		checks := append([]func() error{func() error { return validateDeployment(&clone.Deployment) }}, deploymentCreateChecks(ctx, q, without, s.reservations(), clone)...)
		checks = append(checks, func() error {
			return validateVolumeHolder(without, cloneID, clone.Deployment.ResolvedVolumeID())
		})
		for _, check := range checks {
			if err := check(); err != nil {
				if err := refuse(err); err != nil {
					return err
				}
			}
		}
		staged := without
		staged.Deployments = maps.Clone(without.Deployments)
		staged.Deployments[cloneID] = clone

		ms := []pq.Mutation{pq.CloneMutation(pq.DeploymentMutation(pq.Create, &clone.Deployment), source.Deployment.ID)}
		var outside []*apigen.DeploymentRecord
		for _, prev := range referrers {
			if req.SpaceID != prev.Deployment.SpaceID && req.SpaceID != nodes.DefaultSpaceID {
				outside = append(outside, prev)
				continue
			}
			record, err := values.RewriteReferrer(prev, values.DeploymentReference, source.Deployment.ID, values.ReferenceTarget{ID: cloneID, SpaceID: req.SpaceID})
			if err != nil {
				return err
			}
			if err := validateDeploymentUpdate(ctx, q, staged, s.reservations(), record, 0, nil); err != nil {
				if err := refuse(err, deploymentRef(prev.Deployment.ID)); err != nil {
					return err
				}
			}
			ms = append(ms, pq.DeploymentMutation(pq.Update, &record.Deployment))
		}
		if len(outside) > 0 {
			plan.Refusals = append(plan.Refusals, values.Refusal{Err: values.MoveReferencesOutsideSpaceErr, Entities: values.DeploymentRefs(outside)})
		}

		spaces := map[uint64]struct{}{}
		for _, space := range nodes.ListSpaces(q) {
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
			next := networkpolicies.RewriteDeployment(prev.Value, source.Deployment.ID, cloneID)
			if _, _, err := networkpolicies.ValidateContent(&next, peerSpace); err != nil {
				if err := refuse(err, policyRef(prev.NetworkPolicyID)); err != nil {
					return err
				}
			}
			ms = append(ms, networkpolicies.UpdateMutation(prev, next))
		}

		if req.Preview || len(plan.Refusals) > 0 {
			return finish()
		}
		plan.Clone = ms[0]
		ms = append(ms, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, source.Deployment.ID))
		if req.Stated != nil {
			if err := req.Stated.Check(ctx, q, cloneID, ms); err != nil {
				return err
			}
			b.Group(req.Stated.Group)
		}
		plan.Applied = b.Apply(ctx, ms...)
		return nil
	})
	if req.Preview && errors.Is(err, values.ErrMovePreview) {
		return plan, nil
	}
	if err != nil {
		return nil, err
	}
	return plan, nil
}
