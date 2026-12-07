package webuihandler

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

var VaultDirectoryNameInvalidErr = apigen.NewApiErr("Folder name is not a valid file name", "vault_directory_name_invalid", http.StatusBadRequest)
var VaultDirectoryNotFoundErr = apigen.NewApiErr("Folder not found", "vault_directory_not_found", http.StatusNotFound)
var VaultDirectoryNotEmptyErr = apigen.NewApiErr("Folder is not empty", "vault_directory_not_empty", http.StatusBadRequest)
var VaultDirectoryCycleErr = apigen.NewApiErr("Folder cannot be moved inside itself", "vault_directory_cycle", http.StatusBadRequest)
var VaultDirectoryNameTakenErr = apigen.NewApiErr("A secret, plain value, or folder with this name already exists here", "vault_directory_name_exists", http.StatusBadRequest)
var ValueSpaceMoveUnsupportedErr = apigen.NewApiErr("Moving between spaces is not supported", "value_space_move_unsupported", http.StatusBadRequest)

func mapVaultDirectoryErr(err error) error {
	switch {
	case errors.Is(err, laws.ErrVaultDirectoryNotFound):
		return VaultDirectoryNotFoundErr
	case errors.Is(err, laws.ErrVaultDirectoryNotEmpty):
		return VaultDirectoryNotEmptyErr
	case errors.Is(err, laws.ErrVaultDirectoryCycle):
		return VaultDirectoryCycleErr
	case errors.Is(err, laws.ErrValueSpaceMoveUnsupported):
		return ValueSpaceMoveUnsupportedErr
	case errors.Is(err, laws.ErrValueAlreadyExists):
		return VaultDirectoryNameTakenErr
	case errors.Is(err, laws.ErrValueNameInvalid):
		return VaultDirectoryNameInvalidErr
	}
	return err
}
