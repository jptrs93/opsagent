package deployments

import (
	"context"
	"net/http"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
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

// applyDeployment writes the document as a create or an update and returns
// the version the write made.
func applyDeployment(ctx context.Context, b *state.Block, kind apigen.MutationKind, d *apigen.Deployment) *apigen.DeploymentRecord {
	return b.Apply(ctx, pq.DeploymentMutation(kind, d))[0].DeploymentRecord()
}
