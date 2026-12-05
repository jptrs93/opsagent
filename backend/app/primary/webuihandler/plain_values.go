package webuihandler

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

var PlainValueIDRequiredErr = apigen.NewApiErr("Plain value id is required", "plain_value_id_required", http.StatusBadRequest)
var PlainValueNameInvalidErr = apigen.NewApiErr("Plain value name is not a valid file name", "plain_value_name_invalid", http.StatusBadRequest)
var PlainValueAlreadyExistsErr = apigen.NewApiErr("Plain value name already exists", "plain_value_name_exists", http.StatusBadRequest)
var PlainValueNotFoundErr = apigen.NewApiErr("Plain value not found", "plain_value_not_found", http.StatusNotFound)

func mapPlainValueStoreErr(err error) error {
	switch {
	case errors.Is(err, laws.ErrValueNotFound):
		return PlainValueNotFoundErr
	case errors.Is(err, laws.ErrValueAlreadyExists):
		return PlainValueAlreadyExistsErr
	case errors.Is(err, laws.ErrValueNameInvalid):
		return PlainValueNameInvalidErr
	case errors.Is(err, laws.ErrVaultDirectoryNotFound):
		return VaultDirectoryNotFoundErr
	case errors.Is(err, laws.ErrValueSpaceMoveUnsupported):
		return ValueSpaceMoveUnsupportedErr
	}
	return err
}

const plainValueEntity = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
