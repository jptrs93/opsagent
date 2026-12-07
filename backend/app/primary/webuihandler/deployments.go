package webuihandler

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"io"
	"iter"
	"net/http"
	"slices"
	"strings"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/statetree"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/clusterhandler"
	"github.com/jptrs93/opsagent/backend/lib/engine/versionprovider"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
)

var InvalidRequestBodyErr = apigen.NewApiErr("Invalid request body", "invalid_request_body", http.StatusBadRequest)
var MissingKeyErr = apigen.NewApiErr("Missing deployment identifier", "missing_key", http.StatusBadRequest)

const githubReleaseVersionsDisplayErr = "Releases could not be loaded from GitHub. Please try again."

const deploymentEntity = apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT

func (h *Handler) PostV1DeploymentsRecentlyDeleted(ctx apigen.Context, req *apigen.RecentlyDeletedDeploymentsRequest) (*apigen.RecentlyDeletedDeployments, error) {
	const (
		recentlyDeletedDefaultLimit = 25
		recentlyDeletedMaxLimit     = 200
	)
	limit := int(req.Limit)
	if limit <= 0 || limit > recentlyDeletedMaxLimit {
		limit = recentlyDeletedDefaultLimit
	}
	configs := deployments.Deleted(h.Queries, func(cfg apigen.DeploymentRecord) bool {
		if req.SpaceID.Present && cfg.Deployment.SpaceID != req.SpaceID.Value {
			return false
		}
		return h.canAccess(ctx, vView, eDeployment, cfg.Deployment.SpaceID, cfg.Deployment.ID)
	}, 0)
	total := len(configs)
	from := min(max(int(req.Offset), 0), total)
	page := configs[from:min(from+limit, total)]
	items := make([]apigen.DeletedDeployment, 0, len(page))
	for _, d := range page {
		items = append(items, apigen.DeletedDeployment{Last: statetree.DeploymentWrapperOf(d.Last), Deleted: d.Deleted.Metadata})
	}
	return &apigen.RecentlyDeletedDeployments{Items: items, Total: int32(total)}, nil
}

func (h *Handler) PostV1DeploymentsVersions(ctx apigen.Context, req *apigen.DeploymentVersionsRequest) (*apigen.DeploymentVersions, error) {
	if req.DeploymentID == 0 {
		return nil, MissingKeyErr
	}

	cfg := h.readableDeployment(req.DeploymentID)
	if cfg == nil || cfg.Deployment.Spec.IsZero() {
		return nil, deployrules.NotFoundErr
	}
	if err := h.requireEntityAccess(ctx, vView, eDeployment, cfg.Deployment.SpaceID, cfg.Deployment.ID, deployrules.NotFoundErr); err != nil {
		return nil, err
	}
	container := cfg.Deployment.Spec.Container()
	switch {
	case container != nil && container.Source.Value.NixImageBuild != nil:
		if h.GitVersions == nil {
			return nil, fmt.Errorf("git version loading is not configured")
		}
		repo := container.Source.Value.NixImageBuild.Repo
		branches, branch, commits, err := h.GitVersions.DiscoverVersions(ctx, repo, req.SelectedBranch, 25)
		if err != nil {
			return nil, fmt.Errorf("discovering versions: %w", err)
		}
		return &apigen.DeploymentVersions{
			DeploymentID: req.DeploymentID,
			Source: apigen.DeploymentVersionsSourceOneof{NixImageBuild: &apigen.DeploymentNixImageBuildVersions{
				Branches:       branches,
				SelectedBranch: branch,
				Commits:        derefVersions(commits),
			}},
		}, nil
	case container != nil && container.Source.Value.RemoteImage != nil:
		tags, err := versionprovider.ListContainerImageTags(ctx, container.Source.Value.RemoteImage.Image, h.GithubCredentials)
		if err != nil {
			return nil, fmt.Errorf("listing container image tags: %w", err)
		}
		return &apigen.DeploymentVersions{
			DeploymentID: req.DeploymentID,
			Source:       apigen.DeploymentVersionsSourceOneof{ContainerImage: &apigen.DeploymentContainerImageVersions{Tags: derefVersions(tags)}},
		}, nil
	default:
		return nil, deployrules.NotFoundErr
	}
}

func derefVersions(in []*apigen.Version) []apigen.Version {
	out := make([]apigen.Version, 0, len(in))
	for _, v := range in {
		if v != nil {
			out = append(out, *v)
		}
	}
	return out
}

func githubReleaseVersionsErr(err error) apigen.ApiErr {
	return apigen.NewApiErr(githubReleaseVersionsDisplayErr, err.Error(), http.StatusBadGateway)
}

// PostV1Releases lists the releases of OpenDeploy a node may run, each with
// the hash of its binary for each architecture.
func (h *Handler) PostV1Releases(ctx apigen.Context, req *apigen.ReleasesRequest) (*apigen.Releases, error) {
	if h.GithubReleaseVersions == nil {
		return nil, githubReleaseVersionsErr(fmt.Errorf("github release version loading is not configured"))
	}
	releases, err := h.GithubReleaseVersions.Releases(ctx, nodesoftware.Repo, strings.TrimSpace(req.Version))
	if err != nil {
		return nil, githubReleaseVersionsErr(fmt.Errorf("listing releases: %w", err))
	}
	return &apigen.Releases{Releases: releases}, nil
}

// logQueryTargetNode authorizes a log query and resolves the node hosting the
// requested logs: the deployment's node, the node of the newest instance of a
// deleted deployment, or target_node_id for the log of a component of the
// node, which view_logs on the node allows. The node stores the log of its
// agent as deployment 0 and of its proxy as deployment 1, so the query it is
// sent states that number.
func (h *Handler) logQueryTargetNode(ctx apigen.Context, req *apigen.LogQueryRequest) (uint64, error) {
	if req.NodeComponent != apigen.NodeComponent_NODE_COMPONENT_UNSPECIFIED {
		if req.TargetNodeID == 0 || req.DeploymentID != 0 {
			return 0, MissingKeyErr
		}
		if err := h.requireEntityAccess(ctx, vViewLogs, eNode, 0, req.TargetNodeID, deployrules.NotFoundErr); err != nil {
			return 0, err
		}
		switch req.NodeComponent {
		case apigen.NodeComponent_NODE_COMPONENT_AGENT:
			req.DeploymentID = nodesoftware.AgentLogDeploymentID
		case apigen.NodeComponent_NODE_COMPONENT_NET:
			req.DeploymentID = nodesoftware.NetproxyDeploymentID
		default:
			return 0, MissingKeyErr
		}
		return req.TargetNodeID, nil
	}
	deploymentID := req.DeploymentID
	if deploymentID == 0 {
		return 0, MissingKeyErr
	}
	cfg := h.readableDeployment(deploymentID)
	if cfg == nil {
		return 0, deployrules.NotFoundErr
	}
	if err := h.requireEntityAccess(ctx, vViewLogs, eDeployment, cfg.Deployment.SpaceID, cfg.Deployment.ID, deployrules.NotFoundErr); err != nil {
		return 0, err
	}
	if cfg.Deleted {
		nodes, err := h.deletedDeploymentNodes(ctx, cfg)
		if err != nil {
			return 0, err
		}
		return nodes[0], nil
	}
	return cfg.Deployment.PlacementNodeID(), nil
}

func (h *Handler) PostV1DeploymentsLogQuery(ctx apigen.Context, req *apigen.LogQueryRequest) (*apigen.LogQueryResponse, error) {
	nodeID, err := h.logQueryTargetNode(ctx, req)
	if err != nil {
		return nil, err
	}
	resp, err := h.Cluster.RequestLogQuery(ctx, nodeID, req)
	if err != nil {
		return nil, secondaryLogQueryErr(nodeID, err)
	}
	return resp, nil
}

func secondaryLogQueryErr(nodeID uint64, err error) error {
	var notConnected *clusterhandler.NodeNotConnectedError
	if errors.As(err, &notConnected) {
		return apigen.NewApiErr(fmt.Sprintf("Secondary node %d is not connected", nodeID), "secondary_not_connected", http.StatusBadGateway)
	}
	return apigen.NewApiErr(fmt.Sprintf("Log query on secondary node %d failed: %v", nodeID, err), "secondary_log_query_failed", http.StatusBadGateway)
}

func (h *Handler) PostV1DeploymentsPrepareOutput(ctx apigen.Context, req *apigen.PrepareOutputRequest) iter.Seq2[*apigen.PrepareOutputChunk, error] {
	return func(yield func(*apigen.PrepareOutputChunk, error) bool) {
		if req == nil || req.DeploymentID == 0 {
			yield(nil, MissingKeyErr)
			return
		}

		cfg := h.findConfigByID(req.DeploymentID)
		if cfg == nil {
			yield(nil, deployrules.NotFoundErr)
			return
		}
		if err := h.requireEntityAccess(ctx, vViewLogs, eDeployment, cfg.Deployment.SpaceID, cfg.Deployment.ID, deployrules.NotFoundErr); err != nil {
			yield(nil, err)
			return
		}
		nodeID := cfg.Deployment.PlacementNodeID()
		reader, err := h.Cluster.RequestLogs(nodeID, &apigen.MsgToSecondary{
			DeploymentLogRequest: apigen.Some(apigen.DeploymentLogRequest{PreparerOutput: apigen.Some(*req)}),
		})
		if err != nil {
			yield(nil, apigen.NewApiErr(fmt.Sprintf("Node %d is not connected", nodeID), "secondary_not_connected", 502))
			return
		}
		defer reader.Close()
		go func() {
			<-ctx.Done()
			reader.Close()
		}()
		streamPrepareOutputReader(reader, yield)
	}
}

func streamPrepareOutputReader(r io.Reader, yield func(*apigen.PrepareOutputChunk, error) bool) {
	buf := make([]byte, 32*1024)
	for {
		n, err := r.Read(buf)
		if n > 0 {
			data := make([]byte, n)
			copy(data, buf[:n])
			if !yield(&apigen.PrepareOutputChunk{Data: data}, nil) {
				return
			}
		}
		if err == io.EOF {
			return
		}
		if err != nil {
			yield(nil, err)
			return
		}
	}
}

// findConfigByID resolves a live deployment and answers nil for a deleted one.
// The write endpoints and the live views use it.
func (h *Handler) findConfigByID(deploymentID uint64) *apigen.DeploymentRecord {
	cfg := h.deploymentByID(deploymentID)
	if cfg == nil || cfg.Deleted {
		return nil
	}
	return cfg
}

// readableDeployment also answers for a deleted deployment, with the version
// that deleted it and the document that version removed. Only a read endpoint
// may use it: a write endpoint must keep findConfigByID, which answers nil
// for a deleted deployment.
func (h *Handler) readableDeployment(deploymentID uint64) *apigen.DeploymentRecord {
	if cfg := h.findConfigByID(deploymentID); cfg != nil {
		return cfg
	}
	cfg, err := h.Queries.GetDeletedDeployment(context.Background(), deploymentID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	return erru.Must(cfg, err)
}

// deletedDeploymentNodes never returns an empty list: the log query reads
// its first entry, the node of the newest instance the deployment had.
func (h *Handler) deletedDeploymentNodes(ctx context.Context, cfg *apigen.DeploymentRecord) ([]uint64, error) {
	instances, err := h.Queries.ListInstancesOfDeployment(ctx, cfg.Deployment.ID)
	if err != nil {
		return nil, err
	}
	nodes := make([]uint64, 0, 2)
	for i := len(instances) - 1; i >= 0; i-- {
		if node := instances[i].NodeID; node > 0 && !slices.Contains(nodes, node) {
			nodes = append(nodes, node)
		}
	}
	if node := cfg.Deployment.PlacementNodeID(); len(nodes) == 0 || node > 0 && !slices.Contains(nodes, node) {
		nodes = append(nodes, node)
	}
	return nodes, nil
}

func (h *Handler) deploymentByID(deploymentID uint64) *apigen.DeploymentRecord {
	event, err := h.Queries.GetLatestDeployment(context.Background(), deploymentID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	return erru.Must(event, err)
}
