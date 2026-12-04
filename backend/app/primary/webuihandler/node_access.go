package webuihandler

import (
	"context"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
)

type nodeAccessView struct {
	policies []apigen.NodeAccessPolicy
	spaces   []uint64
}

func (h *Handler) readNodeAccess() *nodeAccessView {
	ctx := context.Background()
	view := &nodeAccessView{policies: erru.Must(h.Queries.NodeAccessPolicyValues(ctx))}
	for _, space := range erru.Must(h.Queries.ListSpaces(ctx)) {
		view.spaces = append(view.spaces, space.ID)
	}
	return view
}

func (h *Handler) runSpaces(ctx apigen.Context, access *nodeAccessView, nodeID uint64) []uint64 {
	out := []uint64{}
	for _, spaceID := range nodeaccess.RunSpaces(access.policies, nodeID, access.spaces) {
		if spaceID != internaldeploy.SpaceID && h.spaceVisible(ctx, spaceID) {
			out = append(out, spaceID)
		}
	}
	return out
}

func (h *Handler) nodeVisibleIn(ctx apigen.Context, access *nodeAccessView, nodeID uint64) bool {
	if h.canAccess(ctx, vView, eNode, 0, nodeID) || h.Authz == nil {
		return true
	}
	return len(h.runSpaces(ctx, access, nodeID)) > 0
}

func (h *Handler) nodeVisible(ctx apigen.Context, nodeID uint64) bool {
	if h.canAccess(ctx, vView, eNode, 0, nodeID) || h.Authz == nil {
		return true
	}
	return h.nodeVisibleIn(ctx, h.readNodeAccess(), nodeID)
}
