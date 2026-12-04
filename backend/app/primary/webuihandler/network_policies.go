package webuihandler

import (
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/networkpolicies"
)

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
