package webuihandler

import (
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/networkpolicies"
)

func (h *Handler) PostV1NetworkPoliciesCreate(ctx apigen.Context, req *apigen.NetworkPolicyCreateRequest) (*apigen.StateFrame, error) {
	policy := &apigen.NetworkPolicy{Action: req.Action, Source: req.Source, Destination: req.Destination, Ports: req.Ports}
	if err := h.validateNetworkPolicyContent(ctx, policy); err != nil {
		return nil, err
	}
	event, err := networkpolicies.Create(h.Store, ctx.Author(), policy)
	if err != nil {
		return nil, err
	}
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, event.NetworkPolicyID), nil
}

func (h *Handler) PostV1NetworkPoliciesUpdate(ctx apigen.Context, req *apigen.NetworkPolicyUpdateRequest) (*apigen.StateFrame, error) {
	current := networkpolicies.ByID(h.Queries, req.ID)
	if current == nil || !h.networkPolicyVisible(ctx, &current.Value) {
		return nil, networkpolicies.NotFoundErr
	}
	if err := h.requireNetworkPolicyWriteAccess(ctx, &current.Value); err != nil {
		return nil, err
	}
	policy := &apigen.NetworkPolicy{Action: req.Action, Source: req.Source, Destination: req.Destination, Ports: req.Ports}
	if err := h.validateNetworkPolicyContent(ctx, policy); err != nil {
		return nil, err
	}
	event, err := networkpolicies.Update(h.Store, req.ID, req.ExpectedBlockSeq, ctx.Author(), policy)
	if err != nil {
		return nil, err
	}
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, event.NetworkPolicyID), nil
}

func (h *Handler) PostV1NetworkPoliciesDelete(ctx apigen.Context, req *apigen.NetworkPolicyDeleteRequest) error {
	current := networkpolicies.ByID(h.Queries, req.ID)
	if current == nil || !h.networkPolicyVisible(ctx, &current.Value) {
		return networkpolicies.NotFoundErr
	}
	if err := h.requireNetworkPolicyWriteAccess(ctx, &current.Value); err != nil {
		return err
	}
	return networkpolicies.Delete(h.Store, req.ID, ctx.Author())
}

func (h *Handler) validateNetworkPolicyContent(ctx apigen.Context, policy *apigen.NetworkPolicy) error {
	sourceSpace, destinationSpace, err := networkpolicies.ValidateContent(policy, func(peer *apigen.NetworkPolicyPeer) (uint64, bool) {
		return networkpolicies.PeerSpace(h.Queries, peer)
	})
	if err != nil {
		return err
	}
	return h.requireNetworkPolicyPeerAccess(ctx, sourceSpace, destinationSpace)
}

func (h *Handler) requireNetworkPolicyPeerAccess(ctx apigen.Context, sourceSpace, destinationSpace uint64) error {
	if err := h.requireEntityAccess(ctx, vUpdate, eSpace, destinationSpace, destinationSpace, networkpolicies.PeerNotFoundErr); err != nil {
		return err
	}
	if !h.spaceVisible(ctx, sourceSpace) {
		return networkpolicies.PeerNotFoundErr
	}
	return nil
}

func (h *Handler) requireNetworkPolicyWriteAccess(ctx apigen.Context, policy *apigen.NetworkPolicy) error {
	destinationSpace, ok := networkpolicies.PeerSpace(h.Queries, &policy.Destination)
	if !ok {
		return h.requireAccess(ctx, vUpdate, eCluster, 0, 0)
	}
	return h.requireEntityAccess(ctx, vUpdate, eSpace, destinationSpace, destinationSpace, networkpolicies.NotFoundErr)
}

func (h *Handler) networkPolicyVisible(ctx apigen.Context, policy *apigen.NetworkPolicy) bool {
	anyResolved := false
	for _, ref := range []*apigen.NetworkPolicyPeer{&policy.Destination, &policy.Source} {
		spaceID, ok := networkpolicies.PeerSpace(h.Queries, ref)
		if !ok {
			continue
		}
		anyResolved = true
		if h.spaceVisible(ctx, spaceID) {
			return true
		}
	}
	return !anyResolved
}
