package webuihandler

import (
	"errors"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"net/http"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var PlainValueNameRequiredErr = apigen.NewApiErr("Plain value name is required", "plain_value_name_required", http.StatusBadRequest)
var PlainValueIDRequiredErr = apigen.NewApiErr("Plain value id is required", "plain_value_id_required", http.StatusBadRequest)
var PlainValueNameInvalidErr = apigen.NewApiErr("Plain value name is not a valid file name", "plain_value_name_invalid", http.StatusBadRequest)
var PlainValueAlreadyExistsErr = apigen.NewApiErr("Plain value name already exists", "plain_value_name_exists", http.StatusBadRequest)
var PlainValueNotFoundErr = apigen.NewApiErr("Plain value not found", "plain_value_not_found", http.StatusNotFound)

func mapPlainValueStoreErr(err error) error {
	switch {
	case errors.Is(err, values.ErrNotFound):
		return PlainValueNotFoundErr
	case errors.Is(err, values.ErrAlreadyExists):
		return PlainValueAlreadyExistsErr
	case errors.Is(err, values.ErrNameInvalid):
		return PlainValueNameInvalidErr
	case errors.Is(err, values.ErrDirectoryNotFound):
		return VaultDirectoryNotFoundErr
	case errors.Is(err, values.ErrSpaceMoveUnsupported):
		return ValueSpaceMoveUnsupportedErr
	}
	return err
}

func (h *Handler) PostV1PlainValuesCreate(ctx apigen.Context, req *apigen.PlainValueCreateRequest) (*apigen.CoreWriteUpdate, error) {
	name := strings.TrimSpace(req.Key)
	if name == "" {
		return nil, PlainValueNameRequiredErr
	}
	if err := h.requireAccess(ctx, vCreate, ePlainValue, valueSpace(req.SpaceID), 0); err != nil {
		return nil, err
	}
	meta, err := values.CreatePlainValue(h.Store, name, req.SpaceID, values.DirectoryID(req.VaultDirectoryID), requestUserID(ctx), req.Value)
	if err != nil {
		return nil, mapPlainValueStoreErr(err)
	}

	return h.written(ctx, meta.Mutation(apigen.AuthzVerb_AUTHZ_VERB_CREATE)), nil
}

func (h *Handler) PostV1PlainValuesSet(ctx apigen.Context, req *apigen.PlainValueSetRequest) (*apigen.CoreWriteUpdate, error) {
	if req.PlainValueID == 0 {
		return nil, PlainValueIDRequiredErr
	}
	if existing, ok := values.GetPlainValue(h.Store.Queries(), req.PlainValueID); !ok {
		return nil, PlainValueNotFoundErr
	} else if err := h.requireEntityAccess(ctx, vUpdate, ePlainValue, existing.SpaceID(), existing.PlainValueID, PlainValueNotFoundErr); err != nil {
		return nil, err
	}
	expected, err := requestedDeploymentVersions(req.UpdateReferencingDeployments, req.ReferencingDeployments)
	if err != nil {
		return nil, err
	}
	meta, _, err := values.AppendPlainValueVersion(h.Store,
		req.PlainValueID,
		req.Value,
		requestUserID(ctx),
		req.UpdateReferencingDeployments,
		expected,
	)
	if err != nil {
		if errors.Is(err, values.ErrNotFound) {
			return nil, PlainValueNotFoundErr
		}
		return nil, versionedValueSetError(err)
	}

	return h.written(ctx, meta.Mutation(apigen.AuthzVerb_AUTHZ_VERB_UPDATE)), nil
}

func (h *Handler) PostV1PlainValuesRename(ctx apigen.Context, req *apigen.PlainValueRenameRequest) (*apigen.CoreWriteUpdate, error) {
	if req.PlainValueID == 0 {
		return nil, PlainValueIDRequiredErr
	}
	if strings.TrimSpace(req.NewKey) == "" {
		return nil, PlainValueNameRequiredErr
	}
	if existing, ok := values.GetPlainValue(h.Store.Queries(), req.PlainValueID); !ok {
		return nil, PlainValueNotFoundErr
	} else if err := h.requireEntityAccess(ctx, vUpdate, ePlainValue, existing.SpaceID(), existing.PlainValueID, PlainValueNotFoundErr); err != nil {
		return nil, err
	}
	meta, err := values.RenamePlainValue(h.Store, req.PlainValueID, strings.TrimSpace(req.NewKey))
	if err != nil {
		return nil, mapPlainValueStoreErr(err)
	}

	return h.written(ctx, meta.Mutation(apigen.AuthzVerb_AUTHZ_VERB_UPDATE)), nil
}

// PostV1PlainValuesMove relocates a plain value within its space's folder tree, or —
// when space_id names another space — moves it there. Version rows and every
// pinned reference are untouched either way. A cross-space move is allowed
// only while nothing outside the destination space references the plain value:
// deployments must be able to keep their pins within their own space, and a
// settings reference pins the value to the global space.
func (h *Handler) PostV1PlainValuesMove(ctx apigen.Context, req *apigen.PlainValueMoveRequest) (*apigen.CoreWriteUpdate, error) {
	if req.PlainValueID == 0 {
		return nil, PlainValueIDRequiredErr
	}
	existing, ok := values.GetPlainValue(h.Store.Queries(), req.PlainValueID)
	if !ok {
		return nil, PlainValueNotFoundErr
	}
	if err := h.requireEntityAccess(ctx, vUpdate, ePlainValue, existing.SpaceID(), existing.PlainValueID, PlainValueNotFoundErr); err != nil {
		return nil, err
	}
	destSpace := nodes.NormalizedUserSpaceID(req.SpaceID.Value)
	spaceChanging := req.SpaceID.Present && destSpace != existing.SpaceID()
	// Moving into another space also needs the right to create a plain value there.
	if spaceChanging {
		if err := h.requireAccess(ctx, vCreate, ePlainValue, valueSpace(req.SpaceID.Value), 0); err != nil {
			return nil, err
		}
	}
	if spaceChanging {
		validate := func(q *pq.Queries) error {
			if destSpace == nodes.DefaultSpaceID {
				return nil
			}
			ids := deployments.IDSet([]uint64{req.PlainValueID})
			if h.settingsUsePlainValueID(ids) {
				return deployments.MoveReferencesOutsideSpaceErr
			}
			live, err := nodes.ReadLiveState(ctx, q)
			if err != nil {
				return err
			}
			if deployments.ReferencesOutsideSpace(live, ids, deployments.PlainValueRefIDs, destSpace) {
				return deployments.MoveReferencesOutsideSpaceErr
			}
			return nil
		}
		if err := values.MovePlainValueSpace(h.Store, req.PlainValueID, req.SpaceID.Value, values.DirectoryID(req.VaultDirectoryID), ctx.AttributionUserID(), validate); err != nil {
			return nil, mapPlainValueStoreErr(err)
		}
		// Tombstone for clients that saw the old space but cannot see the new
		// one — updates a user cannot view are dropped, and nothing else says
		// "gone". The update below re-adds the row where the destination is
		// visible.

	} else if err := values.MovePlainVaultDirectory(h.Store, req.PlainValueID, values.DirectoryID(req.VaultDirectoryID)); err != nil {
		return nil, mapPlainValueStoreErr(err)
	}
	meta, ok := values.GetPlainValue(h.Store.Queries(), req.PlainValueID)
	if !ok {
		return nil, PlainValueNotFoundErr
	}

	return h.written(ctx, meta.Mutation(apigen.AuthzVerb_AUTHZ_VERB_UPDATE)), nil
}

func (h *Handler) PostV1PlainValuesDelete(ctx apigen.Context, req *apigen.PlainValueDeleteRequest) error {
	if req.PlainValueID == 0 {
		return PlainValueIDRequiredErr
	}
	if existing, ok := values.GetPlainValue(h.Store.Queries(), req.PlainValueID); !ok {
		return PlainValueNotFoundErr
	} else if err := h.requireEntityAccess(ctx, vDelete, ePlainValue, existing.SpaceID(), existing.PlainValueID, PlainValueNotFoundErr); err != nil {
		return err
	}
	validate := func(q *pq.Queries) error {
		ids := deployments.IDSet([]uint64{req.PlainValueID})
		if len(ids) == 0 {
			return PlainValueNotFoundErr
		}
		live, err := nodes.ReadLiveState(ctx, q)
		if err != nil {
			return err
		}
		details := append(h.settingsPlainValueRefDetails(ids), deployments.RefDetails(ctx, q, live, ids, deployments.PlainValueRefIDs)...)
		if len(details) > 0 {
			return deployments.ReferenceInUseDetailErr("Plain value", details)
		}
		return nil
	}
	if _, err := values.DeletePlainValue(h.Store, req.PlainValueID, validate); err != nil {
		return mapPlainValueStoreErr(err)
	}

	return nil
}
