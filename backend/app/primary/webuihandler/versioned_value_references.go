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
