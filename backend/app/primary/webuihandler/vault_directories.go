package webuihandler

import (
	"errors"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"net/http"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var VaultDirectoryNameRequiredErr = apigen.NewApiErr("Folder name is required", "vault_directory_name_required", http.StatusBadRequest)
var VaultDirectoryIDRequiredErr = apigen.NewApiErr("Folder id is required", "vault_directory_id_required", http.StatusBadRequest)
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

func (h *Handler) PostV1VaultDirectoriesList(ctx apigen.Context) (*apigen.VaultDirectoryList, error) {
	items := h.filterVaultDirectories(ctx, values.ListDirectories(h.Store.Queries()))
	out := make([]apigen.VaultDirectory, 0, len(items))
	for _, d := range items {
		out = append(out, *d)
	}
	return &apigen.VaultDirectoryList{Items: out}, nil
}

func (h *Handler) PostV1VaultDirectoriesCreate(ctx apigen.Context, req *apigen.VaultDirectoryCreateRequest) (*apigen.VaultDirectory, error) {
	name := strings.TrimSpace(req.Key)
	if name == "" {
		return nil, VaultDirectoryNameRequiredErr
	}
	// Folders hold secrets and plain values, so either create right suffices.
	if err := h.requireAnyAccess(ctx, vCreate, eValues, valueSpace(req.SpaceID), 0); err != nil {
		return nil, err
	}
	row, err := values.CreateDirectory(h.Store, req.SpaceID, values.DirectoryID(req.ParentID), name, requestUserID(ctx))
	if err != nil {
		return nil, mapVaultDirectoryErr(err)
	}

	dir, ok := values.DirectoryMeta(h.Store.Queries(), row.ID)
	if !ok {
		return nil, VaultDirectoryNotFoundErr
	}
	return dir, nil
}

func (h *Handler) PostV1VaultDirectoriesMove(ctx apigen.Context, req *apigen.VaultDirectoryMoveRequest) (*apigen.VaultDirectory, error) {
	if req.DirectoryID == 0 {
		return nil, VaultDirectoryIDRequiredErr
	}
	existing, ok := values.DirectoryMeta(h.Store.Queries(), req.DirectoryID)
	if !ok {
		return nil, VaultDirectoryNotFoundErr
	}
	if err := h.requireAnyEntityAccess(ctx, vUpdate, eValues, existing.SpaceID, 0, VaultDirectoryNotFoundErr); err != nil {
		return nil, err
	}
	if req.SpaceID.Present && req.SpaceID.Value != existing.SpaceID {
		if err := h.requireAnyAccess(ctx, vCreate, eValues, valueSpace(req.SpaceID.Value), 0); err != nil {
			return nil, err
		}
	}
	// The space gate runs first: a rejected cross-space move must not leave the
	// directory reparented into its own space's root as a side effect.
	if req.SpaceID.Present {
		if err := values.MoveDirectorySpace(h.Store, req.DirectoryID, req.SpaceID.Value); err != nil {
			return nil, mapVaultDirectoryErr(err)
		}
	}
	row, err := values.MoveDirectory(h.Store, req.DirectoryID, values.DirectoryID(req.NewParentID), requestUserID(ctx))
	if err != nil {
		return nil, mapVaultDirectoryErr(err)
	}

	dir, ok := values.DirectoryMeta(h.Store.Queries(), row.ID)
	if !ok {
		return nil, VaultDirectoryNotFoundErr
	}
	return dir, nil
}

func (h *Handler) PostV1VaultDirectoriesRename(ctx apigen.Context, req *apigen.VaultDirectoryRenameRequest) (*apigen.VaultDirectory, error) {
	if req.DirectoryID == 0 {
		return nil, VaultDirectoryIDRequiredErr
	}
	if strings.TrimSpace(req.NewKey) == "" {
		return nil, VaultDirectoryNameRequiredErr
	}
	if existing, ok := values.DirectoryMeta(h.Store.Queries(), req.DirectoryID); !ok {
		return nil, VaultDirectoryNotFoundErr
	} else if err := h.requireAnyEntityAccess(ctx, vUpdate, eValues, existing.SpaceID, 0, VaultDirectoryNotFoundErr); err != nil {
		return nil, err
	}
	row, err := values.RenameDirectory(h.Store, req.DirectoryID, strings.TrimSpace(req.NewKey), requestUserID(ctx))
	if err != nil {
		return nil, mapVaultDirectoryErr(err)
	}

	dir, ok := values.DirectoryMeta(h.Store.Queries(), row.ID)
	if !ok {
		return nil, VaultDirectoryNotFoundErr
	}
	return dir, nil
}

func (h *Handler) PostV1VaultDirectoriesDelete(ctx apigen.Context, req *apigen.VaultDirectoryDeleteRequest) error {
	if req.DirectoryID == 0 {
		return VaultDirectoryIDRequiredErr
	}
	if existing, ok := values.DirectoryMeta(h.Store.Queries(), req.DirectoryID); !ok {
		return VaultDirectoryNotFoundErr
	} else if err := h.requireAnyEntityAccess(ctx, vDelete, eValues, existing.SpaceID, 0, VaultDirectoryNotFoundErr); err != nil {
		return err
	}
	if err := values.DeleteDirectory(h.Store, req.DirectoryID, requestUserID(ctx)); err != nil {
		return mapVaultDirectoryErr(err)
	}

	return nil
}
