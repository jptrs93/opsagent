package webuihandler

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var VaultDirectoryNameInvalidErr = apigen.NewApiErr("Folder name is not a valid file name", "vault_directory_name_invalid", http.StatusBadRequest)
var VaultDirectoryNotFoundErr = apigen.NewApiErr("Folder not found", "vault_directory_not_found", http.StatusNotFound)
var VaultDirectoryNotEmptyErr = apigen.NewApiErr("Folder is not empty", "vault_directory_not_empty", http.StatusBadRequest)
var VaultDirectoryCycleErr = apigen.NewApiErr("Folder cannot be moved inside itself", "vault_directory_cycle", http.StatusBadRequest)
var VaultDirectoryNameTakenErr = apigen.NewApiErr("A secret, plain value, or folder with this name already exists here", "vault_directory_name_exists", http.StatusBadRequest)
var ValueSpaceMoveUnsupportedErr = apigen.NewApiErr("Moving between spaces is not supported", "value_space_move_unsupported", http.StatusBadRequest)

func mapVaultDirectoryErr(err error) error {
	switch {
	case errors.Is(err, values.ErrDirectoryNotFound):
		return VaultDirectoryNotFoundErr
	case errors.Is(err, values.ErrDirectoryNotEmpty):
		return VaultDirectoryNotEmptyErr
	case errors.Is(err, values.ErrDirectoryCycle):
		return VaultDirectoryCycleErr
	case errors.Is(err, values.ErrSpaceMoveUnsupported):
		return ValueSpaceMoveUnsupportedErr
	case errors.Is(err, values.ErrAlreadyExists):
		return VaultDirectoryNameTakenErr
	case errors.Is(err, values.ErrNameInvalid):
		return VaultDirectoryNameInvalidErr
	}
	return err
}
