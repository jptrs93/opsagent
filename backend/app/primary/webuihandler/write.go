package webuihandler

import (
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/viewscope"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/write"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var WriteVersionConflictErr = apigen.NewApiErr("The entity changed since it was read", "version_conflict", http.StatusConflict)
var WriteUnchangedErr = apigen.NewApiErr("The update changes nothing", "write_unchanged", http.StatusBadRequest)
var WriteNotWritableErr = apigen.NewApiErr("This entity type and kind of mutation is not written through a write", "write_not_writable", http.StatusBadRequest)
var WriteMalformedErr = apigen.NewApiErr("The mutation is malformed", "write_malformed", http.StatusBadRequest)
var WriteFixedFieldErr = apigen.NewApiErr("A field that is fixed after the create was changed", "write_fixed_field", http.StatusBadRequest)
var WriteGroupErr = apigen.NewApiErr("The write states no operation group that the primary takes", "write_group_unknown", http.StatusBadRequest)
var SpaceNameTakenErr = apigen.NewApiErr("A space with this name exists", "space_name_exists", http.StatusConflict)

// callerAccess answers the permission checks of a write for the caller of a
// request.
type callerAccess struct {
	h   *Handler
	ctx apigen.Context
}

func (a callerAccess) Can(verb apigen.AuthzVerb, kind apigen.AuthzEntityKind, spaceID, entityID uint64) bool {
	return a.h.canAccess(a.ctx, verb, kind, spaceID, entityID)
}

func (a callerAccess) SpaceVisible(spaceID uint64) bool { return a.h.spaceVisible(a.ctx, spaceID) }

func (a callerAccess) NodeVisible(nodeID uint64) bool { return a.h.nodeVisible(a.ctx, nodeID) }

func (h *Handler) writer() *write.Writer {
	w := write.New(h.Store, h.deploymentService())
	if h.SystemConfig != nil {
		w.SettingsChange = h.SystemConfig.CheckSettingsChange
	}
	return w
}

// mapDenied is the API error of a permission a write found missing.
func mapDenied(err error) error {
	if !errors.Is(err, write.ErrDenied) {
		return err
	}
	e := AccessDeniedErr
	var denied *write.Denied
	if errors.As(err, &denied) {
		e.DisplayErr = denied.Detail
	}
	return e
}

// PostV1Write dispatches a write to the pathway of its operation group.
func (h *Handler) PostV1Write(ctx apigen.Context, req *apigen.WriteRequest) (*apigen.BlockFrame, error) {
	switch req.OperationGroupID {
	case apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES:
		applied, err := h.runWrite(ctx, req.Mutations)
		if err != nil {
			return nil, mapWriteErr(err)
		}
		return h.writtenAll(ctx, applied), nil
	case apigen.OperationGroup_OPERATION_GROUP_DEPLOYMENT_MOVE:
		return h.writeDeploymentMove(ctx, req.Mutations)
	case apigen.OperationGroup_OPERATION_GROUP_PLAIN_VALUE_MOVE, apigen.OperationGroup_OPERATION_GROUP_ASSET_MOVE:
		return h.writeValueMove(ctx, req.OperationGroupID, req.Mutations)
	}
	return nil, WriteGroupErr
}

// runWrite runs a write as the caller. It prepares what a write of the
// cluster settings needs beside the state, and after the write it tells the
// holders of state outside the engine: the secret manager drops a deleted
// secret, and the settings service reads the settings again.
func (h *Handler) runWrite(ctx apigen.Context, mutations []apigen.Mutation) ([]apigen.Applied, error) {
	release, done, err := h.prepareSettingsWrite(ctx, mutations)
	if err != nil {
		return nil, err
	}
	defer done()
	applied, err := h.writer().Run(ctx.Author(), callerAccess{h, ctx}, mutations)
	if err != nil {
		release()
		return nil, err
	}
	for i := range applied {
		switch m := &applied[i].Mutation; {
		case h.Secrets != nil && m.Type() == secretEntity && m.Kind() == pq.Delete:
			h.Secrets.Forget(m.EntityID())
		case m.Type() == systemConfigEntity:
			if err := h.SystemConfig.Reload(); err != nil {
				return nil, err
			}
		}
	}
	return applied, nil
}

// writtenAll is the receipt of a write: the leaves the trees now hold for
// each entity the write touched, within what the writer takes. A deleted
// entity has no leaf.
func (h *Handler) writtenAll(ctx apigen.Context, applied []apigen.Applied) *apigen.BlockFrame {
	var frame *apigen.BlockFrame
	h.Store.View(func() {
		trees := h.Store.Trees()
		scope := viewscope.Compute(trees, h.viewerLocked(ctx, trees))
		sent := &statetree.Sent{}
		for i := range applied {
			typ, id := applied[i].Mutation.Type(), applied[i].Mutation.EntityID()
			if element, ok := trees.Element(typ, id); ok {
				trees.Forest.Element(element, scope, state.Versioned(typ), sent)
			}
		}
		frame = h.receiptFrame(sent)
	})
	return frame
}

// mapWriteErr is the API error of a refused write.
func mapWriteErr(err error) error {
	var refusal *write.Refusal
	if !errors.As(err, &refusal) {
		return err
	}
	var inUse *write.InUseError
	switch {
	case errors.Is(err, write.ErrDenied):
		return mapDenied(refusal.Err)
	case errors.Is(err, write.ErrVersion):
		return WriteVersionConflictErr
	case errors.Is(err, write.ErrUnchanged):
		return WriteUnchangedErr
	case errors.Is(err, write.ErrNotWritable):
		return WriteNotWritableErr
	case errors.Is(err, write.ErrShape):
		return apigen.NewApiErr(refusal.Error(), WriteMalformedErr.InternalErr, http.StatusBadRequest)
	case errors.Is(err, write.ErrFixed):
		return WriteFixedFieldErr
	case errors.Is(err, write.ErrNodeInvalid):
		return InvalidNodeRenameErr
	case errors.Is(err, write.ErrNodeNotFound):
		return NodeNotFoundErr
	case errors.Is(err, nodes.ErrDuplicateNodeName):
		return DuplicateNodeNameErr
	case errors.Is(err, nodes.ErrNodeNotMember), errors.Is(err, nodes.ErrNodeIsPrimary):
		return mapNodeLifecycleErr(refusal.Err)
	case errors.Is(err, write.ErrSpaceInvalid):
		return InvalidSpaceErr
	case errors.Is(err, write.ErrSpaceNotFound):
		return SpaceNotFoundErr
	case errors.Is(err, write.ErrSpaceNameTaken):
		return SpaceNameTakenErr
	case errors.As(err, &inUse):
		return apigen.NewApiErr(inUse.Error(), "space_in_use", http.StatusConflict)
	}
	switch refusal.Type {
	case apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:
		return mapVaultDirectoryErr(refusal.Err)
	case apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:
		return mapAssetDirectoryErr(refusal.Err)
	case grantEntity, grantTemplateEntity:
		return mapAuthzErr(refusal.Err)
	case plainValueEntity:
		return mapPlainValueStoreErr(refusal.Err)
	case assetEntity:
		return mapAssetStoreErr(refusal.Err)
	case secretEntity:
		return mapSecretErr(refusal.Err)
	case systemConfigEntity:
		if errors.Is(err, assets.ErrAssetS3ConfigChangeRequiresLocal) {
			return systemconfig.InvalidErr(errors.New("Disable Backup and wait for large assets to migrate locally before changing the large asset S3 configuration"))
		}
		return mapSecretErr(refusal.Err)
	}
	return refusal.Err
}
