package webuihandler

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var AssetDirectoryNotFoundErr = apigen.NewApiErr("Folder not found", "asset_directory_not_found", http.StatusNotFound)
var AssetDirectoryNotEmptyErr = apigen.NewApiErr("Folder is not empty", "asset_directory_not_empty", http.StatusBadRequest)
var AssetDirectoryCycleErr = apigen.NewApiErr("Folder cannot be moved inside itself", "asset_directory_cycle", http.StatusBadRequest)
var AssetDirectoryKeyTakenErr = apigen.NewApiErr("An asset or folder with this name already exists here", "asset_directory_key_exists", http.StatusBadRequest)
var AssetSpaceMoveUnsupportedErr = apigen.NewApiErr("Moving between spaces is not supported", "asset_space_move_unsupported", http.StatusBadRequest)

func mapAssetDirectoryErr(err error) error {
	switch {
	case errors.Is(err, assets.ErrDirectoryNotFound):
		return AssetDirectoryNotFoundErr
	case errors.Is(err, assets.ErrDirectoryNotEmpty):
		return AssetDirectoryNotEmptyErr
	case errors.Is(err, assets.ErrDirectoryCycle):
		return AssetDirectoryCycleErr
	case errors.Is(err, assets.ErrSpaceMoveUnsupported):
		return AssetSpaceMoveUnsupportedErr
	case errors.Is(err, assets.ErrAssetAlreadyExists):
		return AssetDirectoryKeyTakenErr
	case errors.Is(err, assets.ErrAssetKeyInvalid):
		return AssetKeyInvalidErr
	}
	return err
}
