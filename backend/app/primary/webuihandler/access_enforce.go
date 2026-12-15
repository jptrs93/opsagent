package webuihandler

import (
	"database/sql"
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

var AccessDeniedErr = apigen.NewApiErr("Access denied", "access_denied", http.StatusForbidden)

var DelegationNotPermittedErr = apigen.NewApiErr(
	"This action cannot be performed by an agent session",
	"delegation_not_permitted",
	http.StatusForbidden,
)

// principalOf is who a request is made as: its user or its service account.
// A request of neither has none.
func principalOf(ctx apigen.Context) (authz.Principal, bool) {
	switch {
	case ctx.Account != nil:
		return authz.ServiceAccount(ctx.Account.ID), true
	case ctx.User != nil:
		return authz.User(ctx.User.ID), true
	}
	return authz.Principal{}, false
}

func requireHuman(ctx apigen.Context) error {
	if ctx.User == nil {
		return InvalidAuthTokenErr
	}
	if ctx.Delegated {
		return DelegationNotPermittedErr
	}
	return nil
}

const (
	vView     = apigen.AuthzVerb_AUTHZ_VERB_VIEW
	vViewLogs = apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS
	vReveal   = apigen.AuthzVerb_AUTHZ_VERB_REVEAL
	vUpdate   = apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	vCreate   = apigen.AuthzVerb_AUTHZ_VERB_CREATE
	vDelete   = apigen.AuthzVerb_AUTHZ_VERB_DELETE
)

const (
	eSpace      = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE
	eDeployment = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT
	eSecret     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET
	ePlainValue = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE
	eAsset      = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET
	eNode       = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE
	eCluster    = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER
	eUser       = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER
	eAccess     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
	eDomain     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE_DOMAIN_POLICY
)

func (h *Handler) canAccess(ctx apigen.Context, verb apigen.AuthzVerb, entity apigen.AuthzEntityKind, spaceID, entityID uint64) bool {
	req := authz.RequestedAccess{Verb: verb, SpaceID: spaceID, EntityType: entity, EntityID: entityID}
	if h.Authz == nil {
		return authz.SystemSpaceAllows(req)
	}
	who, ok := principalOf(ctx)
	if !ok {
		return false
	}
	req.Delegated = ctx.Delegated
	return h.Authz.HasAccess(who, req)
}

func (h *Handler) requireAccess(ctx apigen.Context, verb apigen.AuthzVerb, entity apigen.AuthzEntityKind, spaceID, entityID uint64) error {
	if !h.canAccess(ctx, verb, entity, spaceID, entityID) {
		return AccessDeniedErr
	}
	return nil
}

func (h *Handler) requireEntityAccess(ctx apigen.Context, verb apigen.AuthzVerb, entity apigen.AuthzEntityKind, spaceID, entityID uint64, notFound error) error {
	if h.canAccess(ctx, verb, entity, spaceID, entityID) {
		return nil
	}
	if verb != vView && h.canAccess(ctx, vView, entity, spaceID, entityID) {
		return AccessDeniedErr
	}
	return notFound
}

func (h *Handler) nodeLogs(ctx apigen.Context, id uint64) error {
	if err := h.requireEntityAccess(ctx, vViewLogs, eNode, 0, id, deployrules.NotFoundErr); err != nil {
		return err
	}
	row, err := h.Store.Queries().GetNodeRowByID(ctx, id)
	if errors.Is(err, sql.ErrNoRows) {
		return deployrules.NotFoundErr
	}
	if err != nil {
		return err
	}
	if !laws.NodeIsMember(&row.Event.Value) {
		return deployrules.NotFoundErr
	}
	return nil
}

func valueSpace(spaceID uint64) uint64 {
	return nodes.NormalizedUserSpaceID(spaceID)
}

func (h *Handler) canCreateDeploymentSomewhere(ctx apigen.Context) bool {
	if h.Authz == nil {
		return true
	}
	for _, space := range nodes.ListSpaces(h.Store.Queries()) {
		if space == nil {
			continue
		}
		if h.canAccess(ctx, vCreate, eDeployment, space.ID, 0) {
			return true
		}
	}
	return false
}

func (h *Handler) spaceVisible(ctx apigen.Context, spaceID uint64) bool {
	if h.Authz == nil {
		return true
	}
	who, ok := principalOf(ctx)
	return ok && h.Authz.SpaceVisible(who, spaceID, ctx.Delegated)
}
