package webuihandler

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/viewscope"
	"github.com/jptrs93/opsagent/backend/lib/laws"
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

// mapDenied is the API error of a permission a write found missing.
func mapDenied(err error) error {
	if !errors.Is(err, state.ErrDenied) {
		return err
	}
	e := AccessDeniedErr
	var denied *state.Denied
	if errors.As(err, &denied) {
		e.DisplayErr = denied.Detail
	}
	return e
}

// PostV1Write is the one write. The mux runs no generated validation on
// the request: the engine checks the write against the types and the laws.
// It submits the write to the engine, which runs the pathway of its
// operation group, and answers with the receipt or with the refusal, so a
// write that was made and a write that was refused are both answered with
// the status 200. What a write of the cluster settings is checked against
// beside the state is checked here, before it is submitted. An error is a failure of the
// primary, or a refusal that no rule gave a class, which is answered as
// the API error it was before the classes.
func (h *Handler) PostV1Write(ctx apigen.Context, req *apigen.WriteRequest) (*apigen.WriteReply, error) {
	receipt, err := h.write(ctx, req)
	if err == nil {
		return &apigen.WriteReply{Result: apigen.WriteReplyResultOneof{Receipt: h.writtenAll(ctx, receipt.Applied)}}, nil
	}
	var refused *state.OperationError
	if errors.As(err, &refused) {
		if rejection, ok := refused.Rejection(); ok {
			slog.InfoContext(ctx, fmt.Sprintf("/v1/write refused: %v", refused))
			return &apigen.WriteReply{Result: apigen.WriteReplyResultOneof{Refused: &rejection}}, nil
		}
	}
	return nil, h.writeErr(err, req.OperationGroupID)
}

// write runs a write and returns the refusal as the engine and the
// admission state it.
func (h *Handler) write(ctx apigen.Context, req *apigen.WriteRequest) (*state.Receipt, error) {
	op := state.Operation{Author: h.author(ctx), Group: req.OperationGroupID, Mutations: req.Mutations}
	if req.OperationGroupID == apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES {
		return h.runWrite(ctx, op)
	}
	return h.submit(ctx, op)
}

// writeErr is the API error of a refusal that has no class.
func (h *Handler) writeErr(err error, group apigen.OperationGroup) error {
	switch group {
	case apigen.OperationGroup_OPERATION_GROUP_DEPLOYMENT_MOVE:
		return h.moveErr(err, deploymentEntity)
	case apigen.OperationGroup_OPERATION_GROUP_PLAIN_VALUE_MOVE:
		return h.moveErr(err, plainValueEntity)
	case apigen.OperationGroup_OPERATION_GROUP_ASSET_MOVE:
		return h.moveErr(err, assetEntity)
	case apigen.OperationGroup_OPERATION_GROUP_SECRET_MOVE:
		return h.moveErr(err, secretEntity)
	}
	return mapWriteErr(err)
}

// author is the author of an operation the caller submits. The engine reads
// the permissions of the operation from it. A handler with no access
// service, which is a handler of a test, allows everything, and writes as
// the node of the primary.
func (h *Handler) author(ctx apigen.Context) apigen.Author {
	if h.Authz == nil {
		return h.Store.Self()
	}
	return ctx.Author()
}

// viewedUpdate submits the update of one entity as the caller, in the group
// of viewed updates. It is the write of a request that names an entity and a
// change, and whose caller holds no state tree to state the entity from: a
// locked user, and an agent. e is the entity the update states, and the
// fields no viewer receives are cleared from it.
func (h *Handler) viewedUpdate(ctx apigen.Context, t apigen.CoreEntityType, id uint64, e apigen.CoreEntityValueOneof) (*state.Receipt, error) {
	md, err := h.Store.Queries().MetadataOf(ctx, t, id)
	if err != nil {
		return nil, err
	}
	if md == nil {
		return nil, fmt.Errorf("the entity %v %d has no metadata", t, id)
	}
	entity := apigen.CoreEntity{Value: e}
	entity.ClearHidden()
	m := apigen.UpdateMutationOf(t, id, entity)
	m.Header.Version = md.Authorship.Version + 1
	return h.submit(ctx, state.Operation{Author: h.author(ctx), Group: apigen.OperationGroup_OPERATION_GROUP_VIEWED_UPDATES, Mutations: []apigen.Mutation{m}})
}

// submit hands an operation to the engine and waits for its block. The wait
// outlives the request: what follows a write runs whether or not the caller
// is still there.
func (h *Handler) submit(ctx apigen.Context, op state.Operation) (*state.Receipt, error) {
	return h.Store.Submit(ctx, op).Wait(context.Background())
}

// runWrite runs a write of entities as the caller. A write that names the
// content of an asset or the cluster settings holds the asset operation
// lock: the content store is outside the state, and the sweep of content
// that no asset names holds the lock too, so the sweep sees the state before
// the write or after it. Before the write it runs the checks of a write of
// the cluster settings that read beside the state. After the write the
// settings service reads the settings again.
func (h *Handler) runWrite(ctx apigen.Context, op state.Operation) (*state.Receipt, error) {
	if readsAssetStore(op) {
		defer h.SystemConfig.LockAssetOperations()()
	}
	release, err := h.prepareSettingsWrite(ctx, op)
	if err != nil {
		return nil, err
	}
	receipt, err := h.submit(ctx, op)
	if err != nil {
		release()
		return nil, err
	}
	for i := range receipt.Applied {
		switch m := &receipt.Applied[i].Mutation; {
		case m.Type() == systemConfigEntity:
			if err := h.SystemConfig.Reload(); err != nil {
				return nil, err
			}
		}
	}
	return receipt, nil
}

// readsAssetStore says whether a rule of the write reads the content store:
// an asset that the write states, and the cluster settings, whose bucket a
// write changes only while the store holds no content in it.
func readsAssetStore(op state.Operation) bool {
	for i := range op.Mutations {
		m := &op.Mutations[i]
		if m.Type() == systemConfigEntity || m.Type() == assetEntity && m.Kind() != pq.Delete {
			return true
		}
	}
	return false
}

// admissionRefusal is the refusal of a write by a rule of its group that
// the caller of the engine checks, stated against mutation i.
func admissionRefusal(op state.Operation, i int, rule apigen.GroupRule, cause error) error {
	return &state.OperationError{Group: op.Group, Mutations: len(op.Mutations), Refusals: []state.Refusal{{
		Err: apigen.AgainstGroup(rule, cause), Index: i, Type: op.Mutations[i].Type(),
	}}}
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

// mapWriteErr is the API error of a refused state.
func mapWriteErr(err error) error {
	var refused *state.OperationError
	if !errors.As(err, &refused) {
		return err
	}
	refusal := refused.Refusals[0]
	var inUse *state.InUseError
	switch {
	case errors.Is(err, state.ErrDenied):
		return mapDenied(refusal.Err)
	case errors.Is(err, state.ErrVersion):
		return WriteVersionConflictErr
	case errors.Is(err, state.ErrUnchanged):
		return WriteUnchangedErr
	case errors.Is(err, state.ErrNotWritable):
		return WriteNotWritableErr
	case errors.Is(err, state.ErrGroupUnknown):
		return WriteGroupErr
	case errors.Is(err, state.ErrShape):
		return apigen.NewApiErr(refused.Error(), WriteMalformedErr.InternalErr, http.StatusBadRequest)
	case errors.Is(err, laws.ErrFixed):
		return WriteFixedFieldErr
	case errors.Is(err, laws.ErrNodeInvalid):
		return InvalidNodeRenameErr
	case errors.Is(err, state.ErrNodeNotFound):
		return NodeNotFoundErr
	case errors.Is(err, laws.ErrDuplicateNodeName):
		return DuplicateNodeNameErr
	case errors.Is(err, laws.ErrNodeNotMember):
		return NodeNotMemberErr
	case errors.Is(err, laws.ErrNodeIsPrimary):
		return NodeIsPrimaryErr
	case errors.Is(err, laws.ErrSpaceInvalid):
		return InvalidSpaceErr
	case errors.Is(err, laws.ErrSpaceNotFound):
		return SpaceNotFoundErr
	case errors.Is(err, state.ErrSpaceNameTaken):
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
		return mapSecretErr(refusal.Err)
	}
	return refusal.Err
}
