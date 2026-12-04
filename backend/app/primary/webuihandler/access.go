package webuihandler

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
)

var AccessNotFoundErr = apigen.NewApiErr("Not found", "access_not_found", http.StatusNotFound)
var AccessBuiltinErr = apigen.NewApiErr("Builtin grant templates are read-only", "access_builtin", http.StatusConflict)
var AccessBuiltinGrantErr = apigen.NewApiErr("A built-in grant cannot be changed", "access_builtin_grant", http.StatusConflict)
var AccessGrantNameTakenErr = apigen.NewApiErr("Grant name already in use", "access_grant_name_taken", http.StatusConflict)
var AccessGrantVersionConflictErr = apigen.NewApiErr("Grant was modified concurrently", "access_grant_version_conflict", http.StatusConflict)
var AccessNameTakenErr = apigen.NewApiErr("Name already in use", "access_name_taken", http.StatusConflict)
var AccessTemplateInUseErr = apigen.NewApiErr("Grant template is referenced by grants", "access_template_in_use", http.StatusConflict)
var AccessLastAdminErr = apigen.NewApiErr("Cannot remove the last access-managing grant", "access_last_admin", http.StatusConflict)

func mapAuthzErr(err error) error {
	switch {
	case err == nil:
		return nil
	case errors.Is(err, authz.ErrBuiltin):
		return AccessBuiltinErr
	case errors.Is(err, authz.ErrNameTaken):
		return AccessNameTakenErr
	case errors.Is(err, authz.ErrTemplateInUse):
		return AccessTemplateInUseErr
	case errors.Is(err, authz.ErrLastAdmin):
		return AccessLastAdminErr
	case errors.Is(err, authz.ErrBuiltinGrant):
		return AccessBuiltinGrantErr
	case errors.Is(err, authz.ErrGrantNameTaken):
		return AccessGrantNameTakenErr
	case errors.Is(err, authz.ErrVersionConflict):
		return AccessGrantVersionConflictErr
	case errors.Is(err, authz.ErrInvalid):
		return apigen.NewApiErr(err.Error(), "access_invalid", http.StatusBadRequest)
	case errors.Is(err, authz.ErrNotFound):
		return AccessNotFoundErr
	default:
		return err
	}
}

const (
	grantEntity         = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT
	grantTemplateEntity = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE
)
