package webuihandler

import (
	"sort"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
)

func (h *Handler) PostV1DeploymentsHistory(ctx apigen.Context, req *apigen.DeploymentHistoryRequest) (*apigen.DeploymentHistory, error) {
	if req.DeploymentID == 0 {
		return nil, MissingKeyErr
	}
	cfg := h.readableDeployment(req.DeploymentID)
	if cfg == nil {
		return nil, deployments.NotFoundErr
	}
	if err := h.requireEntityAccess(ctx, vView, eDeployment, cfg.Deployment.SpaceID, cfg.Deployment.ID, deployments.NotFoundErr); err != nil {
		return nil, err
	}

	configs, err := h.Queries.ListDeploymentVersions(ctx, req.DeploymentID)
	if err != nil {
		return nil, err
	}
	instances, err := h.Queries.ListInstancesOfDeployment(ctx, req.DeploymentID)
	if err != nil {
		return nil, err
	}
	statuses, err := h.Queries.ListInstanceStatusHistoryOfDeployment(ctx, req.DeploymentID)
	if err != nil {
		return nil, err
	}

	entries := make([]apigen.DeploymentHistoryEntry, 0, len(configs)+len(statuses))
	for _, c := range configs {
		version := statetree.DeploymentWrapperOf(c)
		entries = append(entries, apigen.DeploymentHistoryEntry{Value: apigen.DeploymentHistoryEntryValueOneof{Version: &version}})
	}
	for _, s := range statuses {
		entries = append(entries, apigen.DeploymentHistoryEntry{Value: apigen.DeploymentHistoryEntryValueOneof{Status: s}})
	}

	sort.SliceStable(entries, func(i, j int) bool {
		a, b := entrySortTime(&entries[i]), entrySortTime(&entries[j])
		if va, vb := entries[i].Value.Version, entries[j].Value.Version; va != nil && vb != nil && a.Equal(b) {
			return va.Metadata.Authorship.Version > vb.Metadata.Authorship.Version
		}
		return a.After(b)
	})

	return &apigen.DeploymentHistory{Entries: entries, Instances: instances}, nil
}

// A version carries its time in milliseconds and a status in nanoseconds, so
// a version sorts as the newest entry of its millisecond.
func entrySortTime(e *apigen.DeploymentHistoryEntry) time.Time {
	if e.Value.Version != nil {
		return entryTime(e).Add(time.Millisecond - time.Nanosecond)
	}
	return entryTime(e)
}

func entryTime(e *apigen.DeploymentHistoryEntry) time.Time {
	if e.Value.Version != nil {
		return time.UnixMilli(e.Value.Version.Metadata.Acceptance.Time)
	}
	return e.Value.Status.UpdatedAt.Value
}
