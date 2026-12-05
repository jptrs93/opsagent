package webuihandler

import (
	"context"
	"errors"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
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

// PostV1Write submits a write to the engine, which runs the pathway of its
// operation group, and answers with the receipt. What a write is checked
// against beside the state is checked here, before it is submitted.
func (h *Handler) PostV1Write(ctx apigen.Context, req *apigen.WriteRequest) (*apigen.BlockFrame, error) {
	op := state.Operation{Author: h.author(ctx), Group: req.OperationGroupID, Mutations: req.Mutations}
	var (
		receipt *state.Receipt
		err     error
	)
	switch req.OperationGroupID {
	case apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES:
		if receipt, err = h.runWrite(ctx, op); err != nil {
			return nil, mapWriteErr(err)
		}
	case apigen.OperationGroup_OPERATION_GROUP_DEPLOYMENT_MOVE:
		if receipt, err = h.submit(ctx, op); err != nil {
			return nil, h.moveErr(err, deploymentEntity)
		}
	case apigen.OperationGroup_OPERATION_GROUP_PLAIN_VALUE_MOVE:
		if receipt, err = h.submit(ctx, op); err != nil {
			return nil, h.moveErr(err, plainValueEntity)
		}
	case apigen.OperationGroup_OPERATION_GROUP_ASSET_MOVE:
		h.Assets.Exclusive(func() { receipt, err = h.submit(ctx, op) })
		if err != nil {
			return nil, h.moveErr(err, assetEntity)
		}
	default:
		return nil, WriteGroupErr
	}
	return h.writtenAll(ctx, receipt.Applied), nil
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

// submit hands an operation to the engine and waits for its block. The wait
// outlives the request: what follows a write runs whether or not the caller
// is still there.
func (h *Handler) submit(ctx apigen.Context, op state.Operation) (*state.Receipt, error) {
	return h.Store.Submit(ctx, op).Wait(context.Background())
}

// runWrite runs a write of entities as the caller. Before the write it runs
// the checks that read beside the state: the repository and the certificate
// of a deployment, and what a write of the cluster settings needs. After the
// write it tells the holders of state outside the engine: the secret
// manager drops a deleted secret, and the settings service reads the
// settings again.
func (h *Handler) runWrite(ctx apigen.Context, op state.Operation) (*state.Receipt, error) {
	if err := h.admitDeployments(ctx, op.Mutations); err != nil {
		return nil, err
	}
	release, done, err := h.prepareSettingsWrite(ctx, op.Mutations)
	if err != nil {
		return nil, err
	}
	defer done()
	receipt, err := h.submit(ctx, op)
	if err != nil {
		release()
		return nil, err
	}
	for i := range receipt.Applied {
		switch m := &receipt.Applied[i].Mutation; {
		case h.Secrets != nil && m.Type() == secretEntity && m.Kind() == pq.Delete:
			h.Secrets.Forget(m.EntityID())
		case m.Type() == systemConfigEntity:
			if err := h.SystemConfig.Reload(); err != nil {
				return nil, err
			}
		}
	}
	return receipt, nil
}

func (h *Handler) certSecrets() deployments.CertSecretRevealer {
	if h.Secrets == nil {
		return nil
	}
	return h.Secrets
}

// admitDeployments is the checks of the deployments a write states that
// read beside the state. A mutation the caller holds no permission for is
// left to the engine, which refuses it: the checks reach a repository and
// open a secret, and answer nobody else.
func (h *Handler) admitDeployments(ctx apigen.Context, mutations []apigen.Mutation) error {
	admission := &deployments.Admission{Secrets: h.certSecrets(), GitVersions: h.GitVersions}
	for i := range mutations {
		m := &mutations[i]
		e := m.Entity()
		if m.Type() != deploymentEntity || e == nil || e.Value.Deployment == nil {
			continue
		}
		updated := &apigen.DeploymentRecord{Deployment: *e.Value.Deployment}
		var existing *apigen.DeploymentRecord
		verb, spaceID := vCreate, updated.Deployment.SpaceID
		if m.Kind() != pq.Create {
			if existing = h.findConfigByID(m.EntityID()); existing == nil {
				continue
			}
			verb, spaceID = vUpdate, existing.Deployment.SpaceID
		}
		if !h.canAccess(ctx, verb, eDeployment, spaceID, m.EntityID()) {
			continue
		}
		if err := admission.Check(ctx, existing, updated); err != nil {
			return err
		}
	}
	return nil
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
	case errors.Is(err, laws.ErrNodeNotMember), errors.Is(err, laws.ErrNodeIsPrimary):
		return mapNodeLifecycleErr(refusal.Err)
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
