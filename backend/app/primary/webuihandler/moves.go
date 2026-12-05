package webuihandler

import (
	"errors"
	"fmt"
	"net/http"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/grants"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var MovePreviewTypeErr = apigen.NewApiErr("A move preview takes a deployment, a secret, a plain value or an asset", "move_preview_type_invalid", http.StatusBadRequest)

// moveErrMapper is the mapping of the domain errors of the move of an
// entity type.
func moveErrMapper(t apigen.CoreEntityType) func(error) error {
	switch t {
	case secretEntity:
		return func(err error) error { return versionedValueSetError(mapSecretErr(err)) }
	case plainValueEntity:
		return func(err error) error { return versionedValueSetError(mapPlainValueStoreErr(err)) }
	case assetEntity:
		return func(err error) error { return versionedValueSetError(mapAssetStoreErr(err)) }
	}
	return versionedValueSetError
}

func refusalCode(e apigen.ApiErr) string {
	if e.Code == deployrules.InvalidConfigErr.Code && e.InternalErr == e.DisplayErr {
		return deployrules.InvalidConfigErr.InternalErr
	}
	return e.InternalErr
}

func refusalApiErr(r state.Refusal, mapErr func(error) error) (apigen.ApiErr, bool) {
	var apiErr apigen.ApiErr
	ok := errors.As(mapErr(r.Err), &apiErr)
	return apiErr, ok
}

func (h *Handler) entityLabel(ref apigen.EntityRef) string {
	switch ref.EntityType {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		if cfg := h.deploymentByID(ref.EntityID); cfg != nil {
			return fmt.Sprintf("deployment %q (%d)", cfg.Deployment.Name, ref.EntityID)
		}
		return fmt.Sprintf("deployment %d", ref.EntityID)
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		return fmt.Sprintf("network policy %d", ref.EntityID)
	}
	return fmt.Sprintf("entity %d", ref.EntityID)
}

// refusalErr is the error a refused move answers with: the first refusal,
// with the entities it names added to the message.
func (h *Handler) refusalErr(refusals []state.Refusal, mapErr func(error) error) error {
	first := refusals[0]
	apiErr, ok := refusalApiErr(first, mapErr)
	if !ok {
		return first.Err
	}
	if len(first.Entities) > 0 {
		const maxShown = 5
		labels := make([]string, 0, maxShown+1)
		for i, ref := range first.Entities {
			if i == maxShown {
				labels = append(labels, fmt.Sprintf("%d more", len(first.Entities)-maxShown))
				break
			}
			labels = append(labels, h.entityLabel(ref))
		}
		apiErr.DisplayErr += ": " + strings.Join(labels, "; ")
	}
	return apiErr
}

// moveErr is the API error of a refused move of an entity of type t.
func (h *Handler) moveErr(err error, t apigen.CoreEntityType) error {
	mapErr := moveErrMapper(t)
	var refused *state.OperationError
	switch {
	case errors.Is(err, state.ErrVersion):
		return WriteVersionConflictErr
	case errors.Is(err, state.ErrDenied):
		return mapDenied(err)
	case errors.As(err, &refused):
		return h.refusalErr(refused.Refusals, mapErr)
	}
	return mapErr(err)
}

// moveSecret moves a secret to another space and answers with the create of
// the clone. The secret manager seals the clone, so the move is a write of
// its own and not an operation group.
func (h *Handler) moveSecret(ctx apigen.Context, secretID, destSpace, directoryID uint64, expected []apigen.DeploymentExpectedBlockSeq) (*apigen.BlockFrame, error) {
	plan, err := h.Secrets.Move(state.ValueMove{SourceID: secretID, DestSpace: destSpace, Expected: expected, Author: h.author(ctx)}, directoryID)
	if err != nil {
		return nil, h.moveErr(err, secretEntity)
	}
	return h.written(ctx, plan.Clone.Type, plan.Clone.ID), nil
}

// PostV1MovesPreview answers what a move to another space would do now. It
// runs the steps of the move itself, so the referrers and the refusals are
// the ones a write of the move derives. It writes nothing.
func (h *Handler) PostV1MovesPreview(ctx apigen.Context, req *apigen.MovePreviewRequest) (*apigen.MovePreview, error) {
	var (
		plan *state.MovePlan
		err  error
	)
	switch req.EntityType {
	case deploymentEntity, plainValueEntity, assetEntity:
		plan, err = h.Store.PreviewMove(ctx, h.author(ctx), state.MovePreview{Type: req.EntityType, ID: req.EntityID, SpaceID: req.SpaceID, DirectoryID: values.DirectoryID(req.DirectoryID)})
	case secretEntity:
		plan, err = h.Secrets.Move(state.ValueMove{SourceID: req.EntityID, DestSpace: req.SpaceID, Preview: true, Author: h.author(ctx)}, values.DirectoryID(req.DirectoryID))
	default:
		return nil, MovePreviewTypeErr
	}
	if err != nil {
		return nil, h.moveErr(err, req.EntityType)
	}
	mapErr := moveErrMapper(req.EntityType)
	out := &apigen.MovePreview{ReferencingDeployments: plan.Deployments, ReferencingNetworkPolicies: plan.Policies}
	for _, refusal := range plan.Refusals {
		apiErr, ok := refusalApiErr(refusal, mapErr)
		if !ok {
			return nil, refusal.Err
		}
		out.Refusals = append(out.Refusals, apigen.MoveRefusal{Code: refusalCode(apiErr), Message: apiErr.DisplayErr, Entities: refusal.Entities})
	}
	var naming []apigen.AuthzGrant
	if req.EntityType == deploymentEntity {
		if naming, err = grants.GrantsNamingDeployment(ctx, h.Queries, req.EntityID); err != nil {
			return nil, err
		}
	}
	seeAll := h.canAccess(ctx, vView, eAccess, 0, 0)
	for i := range naming {
		if seeAll || ctx.User != nil && authz.GrantSelects(&naming[i], ctx.User.ID) {
			out.GrantIds = append(out.GrantIds, naming[i].ID)
		} else {
			out.HiddenGrants++
		}
	}
	return out, nil
}
