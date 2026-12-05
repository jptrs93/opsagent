package webuihandler

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var InvalidReferencingDeploymentsErr = apigen.NewApiErr(
	"Referencing deployments must contain unique positive IDs",
	"invalid_referencing_deployments",
	http.StatusBadRequest,
)

var ReferencingDeploymentsChangedErr = apigen.NewApiErr(
	"Referencing deployments changed; refresh and try again",
	"referencing_deployments_changed",
	http.StatusConflict,
)

func requestedDeploymentVersions(update bool, refs []apigen.DeploymentExpectedBlockSeq) ([]apigen.DeploymentExpectedBlockSeq, error) {
	if !update && len(refs) != 0 {
		return nil, InvalidReferencingDeploymentsErr
	}
	seen := make(map[uint64]struct{}, len(refs))
	out := make([]apigen.DeploymentExpectedBlockSeq, 0, len(refs))
	for _, ref := range refs {
		if ref.DeploymentID == 0 || ref.ExpectedBlockSeq < 0 {
			return nil, InvalidReferencingDeploymentsErr
		}
		if _, duplicate := seen[ref.DeploymentID]; duplicate {
			return nil, InvalidReferencingDeploymentsErr
		}
		seen[ref.DeploymentID] = struct{}{}
		out = append(out, ref)
	}
	return out, nil
}

func versionedValueSetError(err error) error {
	switch {
	case errors.Is(err, state.ErrInvalidReferencingDeployments):
		return InvalidReferencingDeploymentsErr
	case errors.Is(err, state.ErrReferencingDeploymentsChanged):
		return ReferencingDeploymentsChangedErr
	default:
		return err
	}
}
