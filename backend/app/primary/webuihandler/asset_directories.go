package webuihandler

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

var AssetDirectoryNotFoundErr = apigen.NewApiErr("Folder not found", "asset_directory_not_found", http.StatusNotFound)
var AssetDirectoryNotEmptyErr = apigen.NewApiErr("Folder is not empty", "asset_directory_not_empty", http.StatusBadRequest)
var AssetDirectoryCycleErr = apigen.NewApiErr("Folder cannot be moved inside itself", "asset_directory_cycle", http.StatusBadRequest)
var AssetDirectoryKeyTakenErr = apigen.NewApiErr("An asset or folder with this name already exists here", "asset_directory_key_exists", http.StatusBadRequest)
var AssetSpaceMoveUnsupportedErr = apigen.NewApiErr("Moving between spaces is not supported", "asset_space_move_unsupported", http.StatusBadRequest)

func mapAssetDirectoryErr(err error) error {
	switch {
	case errors.Is(err, laws.ErrAssetDirectoryNotFound):
		return AssetDirectoryNotFoundErr
	case errors.Is(err, laws.ErrAssetDirectoryNotEmpty):
		return AssetDirectoryNotEmptyErr
	case errors.Is(err, laws.ErrAssetDirectoryCycle):
		return AssetDirectoryCycleErr
	case errors.Is(err, laws.ErrAssetSpaceMoveUnsupported):
		return AssetSpaceMoveUnsupportedErr
	case errors.Is(err, laws.ErrAssetAlreadyExists):
		return AssetDirectoryKeyTakenErr
	case errors.Is(err, laws.ErrAssetKeyInvalid):
		return AssetKeyInvalidErr
	}
	return err
}
