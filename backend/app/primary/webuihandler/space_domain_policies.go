package webuihandler

import (
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/spacedomainpolicies"
)

func (h *Handler) PostV1SpaceDomainPoliciesCreate(ctx apigen.Context, req *apigen.SpaceDomainPolicyCreateRequest) (*apigen.StateFrame, error) {
	if err := h.requireAccess(ctx, vCreate, eDomain, 0, 0); err != nil {
		return nil, err
	}
	policy := &apigen.SpaceDomainPolicy{Name: req.Name, Disabled: req.Disabled, Rule: req.Rule}
	if err := spacedomainpolicies.Normalize(policy); err != nil {
		return nil, err
	}
	event, err := spacedomainpolicies.Create(h.Store, ctx.Author(), policy)
	if err != nil {
		return nil, err
	}
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, event.SpaceDomainPolicyID), nil
}

func (h *Handler) PostV1SpaceDomainPoliciesUpdate(ctx apigen.Context, req *apigen.SpaceDomainPolicyUpdateRequest) (*apigen.StateFrame, error) {
	if err := h.requireEntityAccess(ctx, vUpdate, eDomain, 0, req.ID, spacedomainpolicies.NotFoundErr); err != nil {
		return nil, err
	}
	policy := &apigen.SpaceDomainPolicy{Name: req.Name, Disabled: req.Disabled, Rule: req.Rule}
	if err := spacedomainpolicies.Normalize(policy); err != nil {
		return nil, err
	}
	event, err := spacedomainpolicies.Update(h.Store, req.ID, req.ExpectedBlockSeq, ctx.Author(), policy)
	if err != nil {
		return nil, err
	}
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, event.SpaceDomainPolicyID), nil
}

func (h *Handler) PostV1SpaceDomainPoliciesDelete(ctx apigen.Context, req *apigen.SpaceDomainPolicyDeleteRequest) error {
	if err := h.requireEntityAccess(ctx, vDelete, eDomain, 0, req.ID, spacedomainpolicies.NotFoundErr); err != nil {
		return err
	}
	return spacedomainpolicies.Delete(h.Store, req.ID, ctx.Author())
}
