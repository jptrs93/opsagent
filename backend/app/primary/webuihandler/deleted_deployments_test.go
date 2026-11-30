package webuihandler

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/instances"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/lib/metrics/metricstore"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const deploymentViewerID = 4

type deletedFixture struct {
	h       *Handler
	nodeID  uint64
	staging *apigen.Space
	web     *apigen.DeploymentRecord
	webInst *apigen.Instance
	db      *apigen.DeploymentRecord
	dbInst  *apigen.Instance
}

func newDeletedFixture(t *testing.T) *deletedFixture {
	t.Helper()
	h, staging := newEnforcementTestHandler(t)
	users.Write(h.Store, &apigen.User{ID: deploymentViewerID, Name: apigen.Some("depviewer"), ActivatedAt: apigen.Some(time.Now())})
	if _, err := h.Authz.CreateGrant(ruleGrant(deploymentViewerID, allowRule(apigen.AuthzSelector{
		Permissions: exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW),
		Spaces:      exactSpaces(nodes.DefaultSpaceID),
		EntityTypes: exactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT),
		EntityRefs:  allEntityRefs(),
	})), 0); err != nil {
		t.Fatalf("seed deployment viewer grant: %v", err)
	}
	node := ensureTestNode(h.Store, "primary", "primary-id")
	h.NodeID = node.ID
	h.GitVersions = &fakeGitSourceProvider{}
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	h.Metrics = metricstore.Start(ctx, t.TempDir(), 99)

	f := &deletedFixture{h: h, nodeID: node.ID, staging: staging}
	f.web, f.webInst = runAndDelete(t, h, nodes.DefaultSpaceID, "web", node.ID)
	f.db, f.dbInst = runAndDelete(t, h, staging.ID, "db", node.ID)
	return f
}

func runAndDelete(t *testing.T, h *Handler, spaceID uint64, name string, nodeID uint64) (*apigen.DeploymentRecord, *apigen.Instance) {
	t.Helper()
	spec := nixDeploymentSpec("github.com/acme/"+name, "flake.nix")
	created := statetest.MustCreateStoppedDeploymentForNode(h.Store, apigen.Context{}, spaceID, name, nodeID, &spec)
	inst := runStoppedInstance(t, h, created, nodeID)
	deleted := statetest.DeleteDeployment(h.Store, apigen.Context{Ctx: context.Background(), User: &apigen.User{ID: 1}}, created.Deployment.ID)
	if _, err := h.Queries.GetInstance(context.Background(), inst.ID); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("instance %d after the delete: err = %v, want its row pruned", inst.ID, err)
	}
	return deleted, inst
}

func runStoppedInstance(t *testing.T, h *Handler, cfg *apigen.DeploymentRecord, nodeID uint64) *apigen.Instance {
	t.Helper()
	inst := statetest.CreateInstance(h.Store, cfg.Deployment.ID, cfg.Meta.Version, nodeID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	started := time.Now().Add(-time.Minute)
	for _, step := range []struct {
		status   apigen.RunningStatus
		exitCode apigen.Maybe[int32]
	}{
		{apigen.RunningStatus_RUNNING_STATUS_RUNNING, apigen.Maybe[int32]{}},
		{apigen.RunningStatus_RUNNING_STATUS_STOPPED, apigen.Some(int32(0))},
	} {
		instances.WriteStatus(h.Store, inst.ID, func(s *apigen.InstanceStatus) bool {
			s.BumpUpdatedAt()
			s.Runner = apigen.Some(apigen.RunnerStatus{
				DeploymentSpecVersion: cfg.Meta.SpecVersion,
				Status:                step.status,
				LastRestartAt:         apigen.Some(started),
				ExitCode:              step.exitCode,
			})
			return true
		})
	}
	statetest.SetInstanceState(h.Store, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	return inst
}

func apiErrCode(err error) string {
	var apiErr apigen.ApiErr
	if errors.As(err, &apiErr) {
		return apiErr.InternalErr
	}
	return ""
}

func TestDeletedDeploymentHistory(t *testing.T) {
	f := newDeletedFixture(t)
	history := func(ctx apigen.Context, id uint64) (*apigen.DeploymentHistory, error) {
		return f.h.PostV1DeploymentsHistory(ctx, &apigen.DeploymentHistoryRequest{DeploymentID: id})
	}

	got, err := history(enforceCtx(2, false), f.web.Deployment.ID)
	if err != nil {
		t.Fatalf("space admin reads the deleted deployment of its space: %v", err)
	}
	var configs, deleted, statuses int
	for _, e := range got.Entries {
		switch {
		case e.Value.Deployment != nil && e.Value.Deployment.Meta.Deleted:
			deleted++
		case e.Value.Deployment != nil:
			configs++
		case e.Value.Status != nil:
			statuses++
		}
	}
	if configs != 1 || deleted != 1 || statuses != 2 {
		t.Fatalf("entries = %d configs, %d deletes, %d statuses, want 1, 1, 2", configs, deleted, statuses)
	}
	if first := got.Entries[0].Value.Deployment; first == nil || !first.Meta.Deleted || first.Meta.UpdatedActor != 1 {
		t.Fatalf("newest entry = %+v, want the delete by user 1", got.Entries[0].Value)
	}
	if len(got.Instances) != 1 || got.Instances[0].ID != f.webInst.ID || got.Instances[0].NodeID != f.nodeID ||
		got.Instances[0].State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		t.Fatalf("instances = %+v, want instance %d on node %d, finalized", got.Instances, f.webInst.ID, f.nodeID)
	}

	if _, err := history(enforceCtx(deploymentViewerID, false), f.web.Deployment.ID); err != nil {
		t.Fatalf("a viewer of the space reads the history: %v", err)
	}
	if _, err := history(enforceCtx(1, false), f.db.Deployment.ID); err != nil {
		t.Fatalf("cluster admin reads the deleted deployment of staging: %v", err)
	}
	for _, user := range []uint64{2, 3, deploymentViewerID} {
		if _, err := history(enforceCtx(user, false), f.db.Deployment.ID); !errors.Is(err, deployments.NotFoundErr) {
			t.Fatalf("user %d on the deleted deployment of staging: err = %v, want NotFoundErr", user, err)
		}
	}
	if _, err := history(enforceCtx(3, false), f.web.Deployment.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("a user with no deployment access: err = %v, want NotFoundErr", err)
	}
	if _, err := history(enforceCtx(1, false), 4040); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("an unknown deployment: err = %v, want NotFoundErr", err)
	}
}

func TestDeletedDeploymentVersions(t *testing.T) {
	f := newDeletedFixture(t)
	versions := func(ctx apigen.Context, id uint64) (*apigen.DeploymentVersions, error) {
		return f.h.PostV1DeploymentsVersions(ctx, &apigen.DeploymentVersionsRequest{DeploymentID: id})
	}
	for _, user := range []uint64{1, 2, deploymentViewerID} {
		got, err := versions(enforceCtx(user, false), f.web.Deployment.ID)
		if err != nil {
			t.Fatalf("user %d lists the versions of the deleted deployment: %v", user, err)
		}
		if got.DeploymentID != f.web.Deployment.ID || got.Source.NixImageBuild == nil {
			t.Fatalf("versions = %+v, want the nix source of deployment %d", got, f.web.Deployment.ID)
		}
	}
	if _, err := versions(enforceCtx(2, false), f.db.Deployment.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("space admin of another space: err = %v, want NotFoundErr", err)
	}
	if _, err := versions(enforceCtx(3, false), f.web.Deployment.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("a user with no deployment access: err = %v, want NotFoundErr", err)
	}
}

func TestDeletedDeploymentLogQuery(t *testing.T) {
	f := newDeletedFixture(t)
	query := func(ctx apigen.Context, id uint64) error {
		_, err := f.h.PostV1DeploymentsLogQuery(ctx, &apigen.LogQueryRequest{DeploymentID: id})
		return err
	}
	// The fixture runs no log manager: an authorised query of a deployment
	// that resolved reaches the local store and answers that it is not running.
	for _, user := range []uint64{1, 2} {
		if err := query(enforceCtx(user, false), f.web.Deployment.ID); apiErrCode(err) != "log_manager_unavailable" {
			t.Fatalf("user %d queries the logs of the deleted deployment: err = %v, want the query to reach the log store", user, err)
		}
	}
	node, err := f.h.logQueryTargetNode(enforceCtx(1, false), f.db.Deployment.ID, 0)
	if err != nil || node != f.nodeID {
		t.Fatalf("log node of the deleted deployment = %d, %v, want %d", node, err, f.nodeID)
	}
	if err := query(enforceCtx(deploymentViewerID, false), f.web.Deployment.ID); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("a viewer without view_logs: err = %v, want AccessDeniedErr", err)
	}
	if err := query(enforceCtx(2, false), f.db.Deployment.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("space admin of another space: err = %v, want NotFoundErr", err)
	}
	if err := query(enforceCtx(3, false), f.web.Deployment.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("a user with no deployment access: err = %v, want NotFoundErr", err)
	}
}

func TestDeletedDeploymentNodes(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	node := ensureTestNode(h.Store, "primary", "primary-id")
	spec := nixDeploymentSpec("github.com/acme/app", "flake.nix")
	const formerNode = 77

	moved := statetest.MustCreateStoppedDeploymentForNode(h.Store, apigen.Context{}, nodes.DefaultSpaceID, "moved", node.ID, &spec)
	for _, on := range []uint64{formerNode, formerNode, node.ID} {
		inst := statetest.CreateInstance(h.Store, moved.Deployment.ID, moved.Meta.Version, on, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
		statetest.SetInstanceState(h.Store, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	}
	never := statetest.MustCreateStoppedDeploymentForNode(h.Store, apigen.Context{}, nodes.DefaultSpaceID, "never-ran", node.ID, &spec)

	for _, tc := range []struct {
		cfg  *apigen.DeploymentRecord
		want []uint64
	}{
		{statetest.DeleteDeployment(h.Store, apigen.Context{}, moved.Deployment.ID), []uint64{node.ID, formerNode}},
		{statetest.DeleteDeployment(h.Store, apigen.Context{}, never.Deployment.ID), []uint64{node.ID}},
	} {
		got, err := h.deletedDeploymentNodes(context.Background(), tc.cfg)
		if err != nil || !slices.Equal(got, tc.want) {
			t.Fatalf("%s: nodes = %v, %v, want %v", tc.cfg.Deployment.Name, got, err, tc.want)
		}
		metricsNodes, err := h.metricsNodes(context.Background(), tc.cfg)
		if err != nil || !slices.Equal(metricsNodes, tc.want) {
			t.Fatalf("%s: metrics nodes = %v, %v, want %v", tc.cfg.Deployment.Name, metricsNodes, err, tc.want)
		}
	}
}

func TestDeletedDeploymentMetricsQuery(t *testing.T) {
	f := newDeletedFixture(t)
	query := func(ctx apigen.Context, id uint64) (*apigen.MetricsQueryResponse, error) {
		return f.h.PostV1MetricsQuery(ctx, &apigen.MetricsQueryRequest{DeploymentID: id})
	}
	for _, user := range []uint64{1, 2} {
		got, err := query(enforceCtx(user, false), f.web.Deployment.ID)
		if err != nil {
			t.Fatalf("user %d queries the metrics of the deleted deployment: %v", user, err)
		}
		if got.StepMs <= 0 {
			t.Fatalf("response = %+v, want a resolved step", got)
		}
	}
	if _, err := query(enforceCtx(deploymentViewerID, false), f.web.Deployment.ID); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("a viewer without view_logs: err = %v, want AccessDeniedErr", err)
	}
	if _, err := query(enforceCtx(2, false), f.db.Deployment.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("space admin of another space: err = %v, want NotFoundErr", err)
	}
	if _, err := query(enforceCtx(3, false), f.web.Deployment.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("a user with no deployment access: err = %v, want NotFoundErr", err)
	}
}

func TestDeletedDeploymentRunReport(t *testing.T) {
	f := newDeletedFixture(t)
	report := func(ctx apigen.Context, instanceID uint64) (*apigen.DeploymentRunReport, error) {
		return f.h.PostV1DeploymentsRunReport(ctx, &apigen.DeploymentRunReportRequest{InstanceID: instanceID, Run: 1})
	}
	for _, user := range []uint64{1, 2} {
		got, err := report(enforceCtx(user, false), f.webInst.ID)
		if err != nil {
			t.Fatalf("user %d reads a run of the deleted deployment: %v", user, err)
		}
		if got.DeploymentID != f.web.Deployment.ID || got.NodeID != f.nodeID || got.DeploymentVersion != f.web.Meta.Version ||
			got.DeploymentSpecVersion != f.web.Meta.SpecVersion || got.Status != apigen.RunningStatus_RUNNING_STATUS_STOPPED ||
			!got.ExitCode.Present || got.ExitCode.Value != 0 || got.Running {
			t.Fatalf("report = %+v, want the stopped run of deployment %d on node %d", got, f.web.Deployment.ID, f.nodeID)
		}
	}
	if _, err := report(enforceCtx(deploymentViewerID, false), f.webInst.ID); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("a viewer without view_logs: err = %v, want AccessDeniedErr", err)
	}
	if _, err := report(enforceCtx(2, false), f.dbInst.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("space admin of another space: err = %v, want NotFoundErr", err)
	}
	if _, err := report(enforceCtx(3, false), f.webInst.ID); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("a user with no deployment access: err = %v, want NotFoundErr", err)
	}
	if _, err := report(enforceCtx(1, false), 4040); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("an unknown instance: err = %v, want NotFoundErr", err)
	}
}

func TestRunReportOfAPrunedInstanceOfALiveDeploymentStaysNotFound(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	node := ensureTestNode(h.Store, "primary", "primary-id")
	h.NodeID = node.ID
	spec := nixDeploymentSpec("github.com/acme/app", "flake.nix")
	live := statetest.MustCreateStoppedDeploymentForNode(h.Store, apigen.Context{}, nodes.DefaultSpaceID, "live", node.ID, &spec)
	older := runStoppedInstance(t, h, live, node.ID)
	newer := runStoppedInstance(t, h, live, node.ID)
	if _, err := h.Queries.GetInstance(context.Background(), older.ID); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("older final instance: err = %v, want its row pruned", err)
	}
	if _, err := h.PostV1DeploymentsRunReport(enforceCtx(1, false), &apigen.DeploymentRunReportRequest{InstanceID: older.ID, Run: 1}); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("pruned instance of a live deployment: err = %v, want NotFoundErr", err)
	}
	if _, err := h.PostV1DeploymentsRunReport(enforceCtx(1, false), &apigen.DeploymentRunReportRequest{InstanceID: newer.ID, Run: 1}); err != nil {
		t.Fatalf("retained instance of a live deployment: %v", err)
	}
}

func TestDeletedDeploymentStaysClosedToWritesAndLiveViews(t *testing.T) {
	f := newDeletedFixture(t)
	admin := enforceCtx(1, false)
	id := f.web.Deployment.ID
	if _, err := f.h.PostV1DeploymentsUpdate(admin, &apigen.DeploymentUpdateRequest{
		DeploymentID: id,
		Update:       apigen.DeploymentUpdateRequestUpdateOneof{RunningOnly: &apigen.RunningOnlyUpdate{DesiredRunning: true}},
	}); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("update of a deleted deployment: err = %v, want NotFoundErr", err)
	}
	if err := f.h.PostV1DeploymentsDelete(admin, &apigen.DeploymentDeleteRequest{DeploymentID: id}); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("second delete: err = %v, want NotFoundErr", err)
	}
	if _, err := f.h.PostV1DeploymentsGet(admin, &apigen.DeploymentGetRequest{ID: id}); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("get of a deleted deployment: err = %v, want NotFoundErr", err)
	}
}

func TestDeletedDeploymentsListPagesAndFiltersBySpace(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	node := ensureTestNode(h.Store, "primary", "primary-id")
	spec := nixDeploymentSpec("github.com/acme/app", "flake.nix")
	for i, spaceID := range []uint64{nodes.DefaultSpaceID, staging.ID, nodes.DefaultSpaceID, staging.ID, nodes.DefaultSpaceID} {
		cfg := statetest.MustCreateStoppedDeploymentForNode(h.Store, apigen.Context{}, spaceID, fmt.Sprintf("app-%d", i), node.ID, &spec)
		statetest.DeleteDeployment(h.Store, apigen.Context{}, cfg.Deployment.ID)
	}
	list := func(ctx apigen.Context, req apigen.RecentlyDeletedDeploymentsRequest) ([]string, int32) {
		t.Helper()
		res, err := h.PostV1DeploymentsRecentlyDeleted(ctx, &req)
		if err != nil {
			t.Fatalf("list %+v: %v", req, err)
		}
		return deletedNames(res.Items), res.Total
	}
	admin, spaceop, viewer := enforceCtx(1, false), enforceCtx(2, false), enforceCtx(3, false)
	inStaging := apigen.Some(staging.ID)
	for _, tc := range []struct {
		name  string
		ctx   apigen.Context
		req   apigen.RecentlyDeletedDeploymentsRequest
		want  []string
		total int32
	}{
		{"first page", admin, apigen.RecentlyDeletedDeploymentsRequest{Limit: 2}, []string{"app-4", "app-3"}, 5},
		{"second page", admin, apigen.RecentlyDeletedDeploymentsRequest{Limit: 2, Offset: 2}, []string{"app-2", "app-1"}, 5},
		{"last page", admin, apigen.RecentlyDeletedDeploymentsRequest{Limit: 2, Offset: 4}, []string{"app-0"}, 5},
		{"past the end", admin, apigen.RecentlyDeletedDeploymentsRequest{Limit: 2, Offset: 9}, []string{}, 5},
		{"negative offset", admin, apigen.RecentlyDeletedDeploymentsRequest{Limit: 2, Offset: -3}, []string{"app-4", "app-3"}, 5},
		{"one space", admin, apigen.RecentlyDeletedDeploymentsRequest{SpaceID: inStaging}, []string{"app-3", "app-1"}, 2},
		{"one space, second page", admin, apigen.RecentlyDeletedDeploymentsRequest{SpaceID: inStaging, Limit: 1, Offset: 1}, []string{"app-1"}, 2},
		{"a space with none", admin, apigen.RecentlyDeletedDeploymentsRequest{SpaceID: apigen.Some(uint64(4040))}, []string{}, 0},
		{"only the spaces the caller may view", spaceop, apigen.RecentlyDeletedDeploymentsRequest{}, []string{"app-4", "app-2", "app-0"}, 3},
		{"paged within the caller's view", spaceop, apigen.RecentlyDeletedDeploymentsRequest{Limit: 2, Offset: 2}, []string{"app-0"}, 3},
		{"a space the caller may not view", spaceop, apigen.RecentlyDeletedDeploymentsRequest{SpaceID: inStaging}, []string{}, 0},
		{"no deployment access", viewer, apigen.RecentlyDeletedDeploymentsRequest{}, []string{}, 0},
	} {
		got, total := list(tc.ctx, tc.req)
		if !slices.Equal(got, tc.want) || total != tc.total {
			t.Fatalf("%s: got %v of %d, want %v of %d", tc.name, got, total, tc.want, tc.total)
		}
	}
}
