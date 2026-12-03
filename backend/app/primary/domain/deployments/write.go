package deployments

import (
	"context"
	"errors"
	"net/http"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var NotFoundErr = apigen.NewApiErr("Deployment not found", "deployment_not_found", http.StatusNotFound)
var DuplicateErr = apigen.NewApiErr("A deployment with this name, space, and node already exists", "duplicate_deployment", http.StatusConflict)
var VolumeIDNotAllowedErr = apigen.NewApiErr("A new deployment cannot name a volume. Its volume is named by its own id", "deployment_volume_id_not_allowed", http.StatusBadRequest)
var VolumeIDFixedErr = apigen.NewApiErr("The volume of a deployment cannot be changed", "deployment_volume_id_fixed", http.StatusBadRequest)
var VolumeHeldErr = apigen.NewApiErr("The volume is held by another deployment", "deployment_volume_held", http.StatusConflict)

type NixSourceVerifier interface {
	ValidateNixSource(ctx context.Context, repo, commit, flakePath string) (bool, error)
}

type NodeConnectivity interface {
	ConnectedNodes() map[uint64]time.Time
}

type Service struct {
	Store         *state.Engine
	Secrets       *secrets.Manager
	GitVersions   NixSourceVerifier
	Reservations  func() []ingressplan.Reservation
	Cluster       NodeConnectivity
	PrimaryNodeID uint64
}

func (s *Service) reservations() []ingressplan.Reservation {
	if s.Reservations == nil {
		return nil
	}
	return s.Reservations()
}

func (s *Service) Create(ctx apigen.Context, dep *apigen.Deployment) (*apigen.DeploymentRecord, error) {
	if dep.VolumeID.Present {
		return nil, VolumeIDNotAllowedErr
	}
	newDep := &apigen.DeploymentRecord{Deployment: *dep}
	var record *apigen.DeploymentRecord
	if err := preLockValidateDeploymentCreate(s.Store.Queries(), s.Secrets, s.GitVersions, ctx, newDep); err != nil {
		return nil, err
	}
	err := state.Write(s.Store, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		live, err := nodes.ReadLiveState(ctx, q)
		if err != nil {
			return err
		}
		if err := inLockValidateDeploymentCreate(ctx, q, live, s.reservations(), newDep); err != nil {
			return err
		}
		id, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
		if err != nil {
			return err
		}
		created := newDep.Deployment
		created.ID = id
		if err := validateVolumeHolder(live, id, created.ResolvedVolumeID()); err != nil {
			return err
		}
		record = applyDeployment(ctx, b, pq.Create, &created)
		return nil
	})
	return record, err
}

// Update applies the request on top of existing, which the caller loaded and
// authorized. A non-zero expected_block_seq rejects the write when the deployment
// has a mutation newer than the one the caller saw; the same check runs again
// inside the write operation. An update that changes nothing succeeds without writing.
func (s *Service) Update(ctx apigen.Context, existing *apigen.DeploymentRecord, req *apigen.DeploymentUpdateRequest) (*apigen.DeploymentRecord, error) {
	if req.ExpectedBlockSeq != 0 && existing.BlockSeq() > req.ExpectedBlockSeq {
		return nil, InvalidConfigErrf("deployment %d changed since it was loaded", existing.Deployment.ID)
	}
	updated, err := cloneDeployment(existing)
	if err != nil {
		return nil, err
	}
	switch change := req.Update; {
	case change.VersionOnly != nil:
		if err := setTargetVersion(updated, change.VersionOnly.TargetVersion); err != nil {
			return nil, err
		}
	case change.RunningOnly != nil:
		if err := updated.SetWorkloadState(updated.WorkloadVersion(), change.RunningOnly.DesiredRunning); err != nil {
			return nil, InvalidConfigErrf("spec: %v", err)
		}
	case change.Spec != nil:
		updated.Deployment.Spec = change.Spec.Spec
	case change.Restart != nil:
		if internaldeploy.IsSelfConfig(existing) {
			return nil, InvalidConfigErrf("the opendeploy system deployment cannot be restarted")
		}
		if !existing.WorkloadRunning() {
			return nil, InvalidConfigErrf("deployment is not running")
		}
		updated.Deployment.Scheduling.RestartGeneration++
	}
	var record *apigen.DeploymentRecord
	if err := preLockValidateDeploymentUpdate(s.Store.Queries(), s.Secrets, s.GitVersions, ctx, existing, req, updated); err != nil {
		return nil, err
	}
	err = state.Write(s.Store, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		if err := inLockValidateDeploymentUpdate(ctx, q, s.reservations(), updated, req.ExpectedBlockSeq); err != nil {
			return err
		}
		next, err := q.DeploymentUpdate(ctx, req.DeploymentID, &updated.Deployment)
		if errors.Is(err, pq.ErrDeploymentUnchanged) {
			record, err = q.GetLatestDeployment(ctx, req.DeploymentID)
			return err
		}
		if err != nil {
			return err
		}
		record = applyDeployment(ctx, b, pq.Update, next)
		return nil
	})
	return record, err
}

// Delete removes the deployment as long as it has no mutation newer than
// expectedBlockSeq; zero skips the check.
func (s *Service) Delete(ctx apigen.Context, deploymentID uint64, expectedBlockSeq int64) error {
	return state.Write(s.Store, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		if err := inLockValidateDeploymentDelete(ctx, q, s.Cluster, s.PrimaryNodeID, deploymentID, expectedBlockSeq); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, deploymentID))
		return nil
	})
}

// applyDeployment writes the document as a create or an update and returns
// the version the write made.
func applyDeployment(ctx context.Context, b *state.Block, kind apigen.MutationKind, d *apigen.Deployment) *apigen.DeploymentRecord {
	return b.Apply(ctx, pq.DeploymentMutation(kind, d))[0].DeploymentRecord()
}

func cloneDeployment(cfg *apigen.DeploymentRecord) (*apigen.DeploymentRecord, error) {
	spec, err := cloneDeploymentSpec(&cfg.Deployment.Spec)
	if err != nil {
		return nil, err
	}
	updated := *cfg
	updated.Deployment.Spec = *spec
	return &updated, nil
}

func setTargetVersion(updated *apigen.DeploymentRecord, targetVersion string) error {
	if err := updated.SetWorkloadState(targetVersion, true); err != nil {
		return InvalidConfigErrf("spec: %v", err)
	}
	return nil
}
