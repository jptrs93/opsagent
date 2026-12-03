package webuihandler

import (
	"github.com/jptrs93/opsagent/backend/apigen"
)

// filterIngressDiagnostics keeps the diagnostics of deployments the caller may
// view. The result always carries a list so the client can treat it as a
// snapshot.
func (h *Handler) filterIngressDiagnostics(ctx apigen.Context, list *apigen.IngressDiagnosticList) apigen.Maybe[apigen.IngressDiagnosticList] {
	out := apigen.IngressDiagnosticList{Items: []apigen.IngressDiagnostic{}}
	if list == nil {
		return apigen.Some(out)
	}
	for _, item := range list.Items {
		cfg := h.findConfigByID(item.DeploymentID)
		if cfg == nil || !h.canAccess(ctx, vView, eDeployment, cfg.Deployment.SpaceID, cfg.Deployment.ID) {
			continue
		}
		out.Items = append(out.Items, item)
	}
	return apigen.Some(out)
}
