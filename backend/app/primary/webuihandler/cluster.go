package webuihandler

import (
	"database/sql"
	"errors"
	"net/http"
	"strings"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var InvalidNodeRenameErr = apigen.NewApiErr("Node name and identifier are required", "invalid_node_rename", http.StatusBadRequest)
var NodeNotFoundErr = apigen.NewApiErr("Node not found", "node_not_found", http.StatusNotFound)
var DuplicateNodeNameErr = apigen.NewApiErr("A node with this display name already exists", "duplicate_node_name", http.StatusConflict)

const nodeEntity = apigen.CoreEntityType_CORE_ENTITY_NODE

var NodeNotMemberErr = apigen.NewApiErr("Node is not a cluster member", "node_not_member", http.StatusConflict)
var NodeIsPrimaryErr = apigen.NewApiErr("The primary node cannot be drained or evicted", "node_is_primary", http.StatusBadRequest)
var InvalidNodeRequestErr = apigen.NewApiErr("Node identifier is required", "invalid_node_request", http.StatusBadRequest)

func (h *Handler) PostV1NodesExposure(ctx apigen.Context, req *apigen.NodeExposureRequest) (*apigen.NodeExposure, error) {
	if req == nil || strings.TrimSpace(req.Identifier) == "" {
		return nil, InvalidNodeRequestErr
	}
	row, err := h.Queries.GetNodeRowByIdentifier(ctx, strings.TrimSpace(req.Identifier))
	if errors.Is(err, sql.ErrNoRows) {
		return nil, NodeNotFoundErr
	}
	if err != nil {
		return nil, err
	}
	nodeID := row.Event.NodeID
	if !h.nodeVisible(ctx, nodeID) {
		return nil, NodeNotFoundErr
	}
	if err := h.requireAccess(ctx, vDelete, eNode, 0, nodeID); err != nil {
		return nil, err
	}
	exposure, err := nodes.NodeExposure(ctx, h.Queries, nodeID)
	if err != nil {
		return nil, err
	}
	out := &apigen.NodeExposure{NodeID: nodeID, GithubToken: exposure.GithubToken, AcmeHostnames: exposure.AcmeHostnames}
	for _, cfg := range exposure.Deployments {
		out.Deployments = append(out.Deployments, apigen.NodeExposureItem{ID: cfg.Deployment.ID, Name: cfg.Deployment.Name, SpaceID: cfg.Deployment.SpaceID, Version: cfg.Version()})
	}
	for _, cfg := range exposure.IssuedTLSDeployments {
		out.IssuedTlsDeployments = append(out.IssuedTlsDeployments, apigen.NodeExposureItem{ID: cfg.Deployment.ID, Name: cfg.Deployment.Name, SpaceID: cfg.Deployment.SpaceID, Version: cfg.Version()})
	}
	for _, ref := range exposure.Secrets {
		item := apigen.NodeExposureItem{ID: ref.ID, Version: ref.Version}
		if h.Secrets != nil {
			if meta, ok := h.Secrets.MetaByRef(ref); ok {
				item.Name, item.SpaceID = meta.Key, meta.SpaceID
			}
		}
		out.Secrets = append(out.Secrets, item)
	}
	for _, ref := range exposure.Configs {
		item := apigen.NodeExposureItem{ID: ref.ID, Version: ref.Version}
		if version, ok := values.GetPlainValueVersion(h.Queries, ref); ok {
			item.Name, item.SpaceID = version.Key, version.SpaceID
		}
		out.PlainValues = append(out.PlainValues, item)
	}
	return out, nil
}

func (h *Handler) nodeByIdentifier(identifier string) *state.Node {
	for _, node := range nodes.ListNodes(h.Store.Queries()) {
		if node != nil && node.Identifier == identifier {
			return node
		}
	}
	return nil
}
