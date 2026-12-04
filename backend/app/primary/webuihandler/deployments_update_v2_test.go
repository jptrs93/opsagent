package webuihandler

import (
	"context"
	"errors"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func newV2DeploymentHandler(t *testing.T) (*Handler, *apigen.DeploymentRecord, *state.Engine) {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	node := ensureTestNode(store, "primary", "primary")
	h := &Handler{SystemConfig: testConfigService(t, store), Store: store, Queries: store.Queries()}
	cfg, err := h.deploymentsCreate(apigen.Context{}, &deploymentCreateRequest{
		SpaceID: 1, Name: "web",
		Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec:       remoteDeploymentSpec("nginx", hostNetworking()),
	})
	if err != nil {
		t.Fatalf("create deployment: %v", err)
	}
	return h, cfg, store
}

func TestPostV2DeploymentsUpdateVersionOnly(t *testing.T) {
	h, cfg, _ := newV2DeploymentHandler(t)
	updated, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      cfg.Version() + 1,
		Update:       deploymentUpdateOneof{VersionOnly: &versionOnlyUpdate{TargetVersion: "1.29"}},
	})
	if err != nil {
		t.Fatalf("version-only update: %v", err)
	}
	if updated.WorkloadVersion() != "1.29" || !updated.WorkloadRunning() {
		t.Fatalf("workload state = %q/%v, want 1.29/running", updated.WorkloadVersion(), updated.WorkloadRunning())
	}
	if updated.Version() != cfg.Version()+1 || updated.Deployment.SpaceID != cfg.Deployment.SpaceID {
		t.Fatalf("version = %d space %d, want %d space %d",
			updated.Version(), updated.Deployment.SpaceID, cfg.Version()+1, cfg.Deployment.SpaceID)
	}
	if updated.Deployment.Spec.Workload.Value.Container.Source.Value.RemoteImage.Image != "nginx" {
		t.Fatalf("image = %q, rest of spec must be untouched", updated.Deployment.Spec.Workload.Value.Container.Source.Value.RemoteImage.Image)
	}
	if _, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      updated.Version() + 1,
		Update:       deploymentUpdateOneof{VersionOnly: &versionOnlyUpdate{}},
	}); err == nil || !strings.Contains(err.Error(), "no version to start") {
		t.Fatalf("empty target version err = %v, want rejection", err)
	}
}

func TestPostV2DeploymentsUpdateRunningOnly(t *testing.T) {
	h, cfg, _ := newV2DeploymentHandler(t)

	if _, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      cfg.Version() + 1,
		Update:       deploymentUpdateOneof{RunningOnly: &runningOnlyUpdate{DesiredRunning: true}},
	}); err == nil || !strings.Contains(err.Error(), "no version to start") {
		t.Fatalf("start without version err = %v, want rejection", err)
	}

	running, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      cfg.Version() + 1,
		Update:       deploymentUpdateOneof{VersionOnly: &versionOnlyUpdate{TargetVersion: "1.29"}},
	})
	if err != nil {
		t.Fatalf("version-only update: %v", err)
	}
	stopped, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      running.Version() + 1,
		Update:       deploymentUpdateOneof{RunningOnly: &runningOnlyUpdate{DesiredRunning: false}},
	})
	if err != nil {
		t.Fatalf("stop: %v", err)
	}
	if stopped.WorkloadRunning() || stopped.WorkloadVersion() != "1.29" {
		t.Fatalf("stopped state = %q/%v, want version preserved and not running", stopped.WorkloadVersion(), stopped.WorkloadRunning())
	}
	started, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      stopped.Version() + 1,
		Update:       deploymentUpdateOneof{RunningOnly: &runningOnlyUpdate{DesiredRunning: true}},
	})
	if err != nil {
		t.Fatalf("start: %v", err)
	}
	if !started.WorkloadRunning() || started.WorkloadVersion() != "1.29" {
		t.Fatalf("started state = %q/%v, want preserved version running", started.WorkloadVersion(), started.WorkloadRunning())
	}
}

func TestPostV2DeploymentsUpdateRestart(t *testing.T) {
	h, cfg, _ := newV2DeploymentHandler(t)
	if _, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      cfg.Version() + 1,
		Update:       deploymentUpdateOneof{Restart: &restartUpdate{}},
	}); err == nil || !strings.Contains(err.Error(), "not running") {
		t.Fatalf("restart stopped err = %v, want rejection", err)
	}
	running, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      cfg.Version() + 1,
		Update:       deploymentUpdateOneof{VersionOnly: &versionOnlyUpdate{TargetVersion: "1.29"}},
	})
	if err != nil {
		t.Fatalf("version-only update: %v", err)
	}
	restarted, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      running.Version() + 1,
		Update:       deploymentUpdateOneof{Restart: &restartUpdate{}},
	})
	if err != nil {
		t.Fatalf("restart: %v", err)
	}
	if restarted.Version() != running.Version()+1 || !pq.DeploymentSpecsEqual(&restarted.Deployment.Spec, &running.Deployment.Spec) {
		t.Fatalf("restart version = %d, want %d with the spec unchanged", restarted.Version(), running.Version()+1)
	}
	if !restarted.WorkloadRunning() || restarted.WorkloadVersion() != "1.29" {
		t.Fatalf("restart state = %q/%v, want 1.29 running", restarted.WorkloadVersion(), restarted.WorkloadRunning())
	}
	if _, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      running.Version() + 1,
		Update:       deploymentUpdateOneof{Restart: &restartUpdate{}},
	}); !errors.Is(err, WriteVersionConflictErr) {
		t.Fatalf("stale restart err = %v, want %v", err, WriteVersionConflictErr)
	}
}

func TestPostV2DeploymentsUpdateSpec(t *testing.T) {
	h, cfg, _ := newV2DeploymentHandler(t)
	spec := remoteDeploymentSpec("nginx", hostNetworking())
	spec.Workload.Value.Container.Version = "2.8"
	spec.Workload.Value.Container.Runtime.User = "1000"
	updated, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      cfg.Version() + 1,
		Update:       deploymentUpdateOneof{Spec: &specUpdate{Spec: spec}},
	})
	if err != nil {
		t.Fatalf("spec update: %v", err)
	}
	if updated.Deployment.Spec.Workload.Value.Container.Runtime.User != "1000" ||
		updated.WorkloadVersion() != "2.8" || updated.WorkloadRunning() != cfg.WorkloadRunning() {
		t.Fatalf("updated spec = %+v, want user 1000 at 2.8 with running state unchanged", updated.Deployment.Spec.Workload.Value.Container)
	}
	if updated.Version() != cfg.Version()+1 {
		t.Fatalf("version = %d, want %d", updated.Version(), cfg.Version()+1)
	}

	before := lastBlockSeq(t, h)
	if _, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      updated.Version() + 1,
		Update:       deploymentUpdateOneof{Spec: &specUpdate{Spec: spec}},
	}); !errors.Is(err, WriteUnchangedErr) || lastBlockSeq(t, h) != before {
		t.Fatalf("no-op spec update = %v at block %d, want %v and no write past block %d", err, lastBlockSeq(t, h), WriteUnchangedErr, before)
	}
	if current := h.findConfigByID(cfg.Deployment.ID); current.Version() != updated.Version() {
		t.Fatalf("version after a no-op spec update = %d, want %d", current.Version(), updated.Version())
	}
}

func TestPostV2DeploymentsUpdateGuardCoversAllKinds(t *testing.T) {
	h, cfg, _ := newV2DeploymentHandler(t)
	stale := cfg.Version() + 1
	spec := remoteDeploymentSpec("nginx", hostNetworking())
	spec.Workload.Value.Container.Version = "2.8"
	if _, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      stale,
		Update:       deploymentUpdateOneof{Spec: &specUpdate{Spec: spec}},
	}); err != nil {
		t.Fatalf("spec update: %v", err)
	}
	if _, err := h.deploymentsUpdate(apigen.Context{}, &deploymentUpdateRequest{
		DeploymentID: cfg.Deployment.ID,
		Version:      stale,
		Update:       deploymentUpdateOneof{VersionOnly: &versionOnlyUpdate{TargetVersion: "1.29"}},
	}); !errors.Is(err, WriteVersionConflictErr) {
		t.Fatalf("stale guard after a spec update err = %v, want %v", err, WriteVersionConflictErr)
	}
}

func TestPostV2DeploymentsUpdateNixVerification(t *testing.T) {
	t.Run("starting stopped verifies and failure does not update", func(t *testing.T) {
		h, cfg, provider := newNixDeploymentHandler(t, false)
		provider.sourceErr = errors.New("remote unavailable")
		req := &deploymentUpdateRequest{
			DeploymentID: cfg.Deployment.ID,
			Version:      cfg.Version() + 1,
			Update:       deploymentUpdateOneof{RunningOnly: &runningOnlyUpdate{DesiredRunning: true}},
		}
		if _, err := h.deploymentsUpdate(apigen.Context{Ctx: context.Background()}, req); err == nil {
			t.Fatal("expected source verification failure")
		}
		unchanged := h.findConfigByID(cfg.Deployment.ID)
		if unchanged.Version() != cfg.Version() || unchanged.WorkloadRunning() {
			t.Fatalf("deployment changed after failed verification: %+v", unchanged)
		}
		provider.sourceErr = nil
		provider.sourceCommitValid = true
		if _, err := h.deploymentsUpdate(apigen.Context{Ctx: context.Background()}, req); err != nil {
			t.Fatal(err)
		}
		if len(provider.validateCalls) != 2 {
			t.Fatalf("source calls = %v", provider.validateCalls)
		}
	})

	t.Run("target version change verifies", func(t *testing.T) {
		h, cfg, provider := newNixDeploymentHandler(t, true)
		provider.validateCalls = nil
		if _, err := h.deploymentsUpdate(apigen.Context{Ctx: context.Background()}, &deploymentUpdateRequest{
			DeploymentID: cfg.Deployment.ID,
			Version:      cfg.Version() + 1,
			Update:       deploymentUpdateOneof{VersionOnly: &versionOnlyUpdate{TargetVersion: testNixCommit2}},
		}); err != nil {
			t.Fatal(err)
		}
		if len(provider.validateCalls) != 1 || provider.validateCalls[0].commit != testNixCommit2 {
			t.Fatalf("source calls = %+v", provider.validateCalls)
		}
	})

	t.Run("stop skips provider", func(t *testing.T) {
		h, cfg, provider := newNixDeploymentHandler(t, true)
		provider.validateCalls = nil
		provider.sourceErr = errors.New("must not be called")
		stopped, err := h.deploymentsUpdate(apigen.Context{Ctx: context.Background()}, &deploymentUpdateRequest{
			DeploymentID: cfg.Deployment.ID,
			Version:      cfg.Version() + 1,
			Update:       deploymentUpdateOneof{RunningOnly: &runningOnlyUpdate{DesiredRunning: false}},
		})
		if err != nil {
			t.Fatal(err)
		}
		if stopped.WorkloadRunning() || stopped.WorkloadVersion() != testNixCommit {
			t.Fatalf("stopped state = %q/%v, want preserved version", stopped.WorkloadVersion(), stopped.WorkloadRunning())
		}
		if len(provider.validateCalls) != 0 {
			t.Fatalf("source calls = %+v", provider.validateCalls)
		}
	})

	t.Run("spec change while running verifies", func(t *testing.T) {
		h, cfg, provider := newNixDeploymentHandler(t, true)
		provider.validateCalls = nil
		spec := nixDeploymentSpec("github.com/acme/other", "nix/app/flake.nix")
		if _, err := h.deploymentsUpdate(apigen.Context{Ctx: context.Background()}, &deploymentUpdateRequest{
			DeploymentID: cfg.Deployment.ID,
			Version:      cfg.Version() + 1,
			Update:       deploymentUpdateOneof{Spec: &specUpdate{Spec: spec}},
		}); err != nil {
			t.Fatal(err)
		}
		if len(provider.validateCalls) != 1 || provider.validateCalls[0].repo != "github.com/acme/other" || provider.validateCalls[0].commit != testNixCommit {
			t.Fatalf("source calls = %+v", provider.validateCalls)
		}
	})

	t.Run("no-op version update skips provider and store", func(t *testing.T) {
		h, cfg, provider := newNixDeploymentHandler(t, true)
		provider.validateCalls = nil
		_, err := h.deploymentsUpdate(apigen.Context{Ctx: context.Background()}, &deploymentUpdateRequest{
			DeploymentID: cfg.Deployment.ID,
			Version:      cfg.Version() + 1,
			Update:       deploymentUpdateOneof{VersionOnly: &versionOnlyUpdate{TargetVersion: testNixCommit}},
		})
		if !errors.Is(err, WriteUnchangedErr) || len(provider.validateCalls) != 0 {
			t.Fatalf("no-op err %v calls %+v, want %v and no source calls", err, provider.validateCalls, WriteUnchangedErr)
		}
		if current := erru.Must(h.Store.Queries().GetLatestDeployment(context.Background(), cfg.Deployment.ID)); current.Version() != cfg.Version() {
			t.Fatalf("store version = %d, want unchanged %d", current.Version(), cfg.Version())
		}
	})

	t.Run("stopped source kind change clears incompatible version", func(t *testing.T) {
		store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
		node := ensureTestNode(store, "primary", "primary")
		provider := &fakeGitSourceProvider{sourceErr: errors.New("must not be called")}
		h := &Handler{SystemConfig: testConfigService(t, store), Store: store, Queries: store.Queries(), GitVersions: provider}
		cfg, err := h.deploymentsCreate(apigen.Context{Ctx: context.Background()}, &deploymentCreateRequest{
			SpaceID: 1, Name: "web",
			Scheduling: apigen.DedicatedScheduling(false, node.ID),
			Spec: func() apigen.DeploymentSpec {
				spec := remoteDeploymentSpec("nginx", hostNetworking())
				spec.Workload.Value.Container.Version = "latest"
				return spec
			}(),
		})
		if err != nil {
			t.Fatal(err)
		}
		if _, err := h.deploymentsUpdate(apigen.Context{Ctx: context.Background()}, &deploymentUpdateRequest{
			DeploymentID: cfg.Deployment.ID,
			Version:      cfg.Version() + 1,
			Update:       deploymentUpdateOneof{Spec: &specUpdate{Spec: nixDeploymentSpecWithVersion("github.com/acme/app", "flake.nix", "latest")}},
		}); err != nil {
			t.Fatal(err)
		}
		updated := h.findConfigByID(cfg.Deployment.ID)
		if updated.WorkloadVersion() != "" || updated.WorkloadRunning() {
			t.Fatalf("workload state = %+v, want stopped with empty version", updated.Deployment.Spec.Workload.Value.Container)
		}
		if len(provider.validateCalls) != 0 {
			t.Fatalf("source calls = %+v", provider.validateCalls)
		}
	})

	t.Run("stopped spec source change clears incompatible version", func(t *testing.T) {
		h, cfg, provider := newNixDeploymentHandler(t, false)
		provider.validateCalls = nil
		spec := nixDeploymentSpecWithVersion("github.com/acme/other", "flake.nix", testNixCommit)
		if _, err := h.deploymentsUpdate(apigen.Context{Ctx: context.Background()}, &deploymentUpdateRequest{
			DeploymentID: cfg.Deployment.ID,
			Version:      cfg.Version() + 1,
			Update:       deploymentUpdateOneof{Spec: &specUpdate{Spec: spec}},
		}); err != nil {
			t.Fatal(err)
		}
		updated := h.findConfigByID(cfg.Deployment.ID)
		if updated.WorkloadVersion() != "" || updated.WorkloadRunning() {
			t.Fatalf("workload state = %+v, want stopped with empty version", updated.Deployment.Spec.Workload.Value.Container)
		}
		if len(provider.validateCalls) != 0 {
			t.Fatalf("source calls = %+v", provider.validateCalls)
		}
	})
}

func TestADeploymentWriteStatesTheNormalForm(t *testing.T) {
	h, cfg, _ := newV2DeploymentHandler(t)
	ctx := apigen.Context{}
	unclean := remoteDeploymentSpec("nginx", hostNetworking())
	unclean.Container().Runtime.OverrideCommand = []string{" nginx ", "-g"}
	before := lastBlockSeq(t, h)

	create := &apigen.Deployment{SpaceID: 1, Name: "api", Scheduling: cfg.Deployment.Scheduling, Spec: unclean}
	if _, err := writeEntity(h, ctx, pq.Create, deploymentEntity, 0, apigen.CoreEntityValueOneof{Deployment: create}); !errors.Is(err, deployments.NotNormalErr) {
		t.Fatalf("a create whose spec is not in normal form: err = %v, want %v", err, deployments.NotNormalErr)
	}
	update := copyDeployment(&cfg.Deployment)
	update.Spec = unclean
	if _, err := writeEntity(h, ctx, pq.Update, deploymentEntity, update.ID, apigen.CoreEntityValueOneof{Deployment: update}); !errors.Is(err, deployments.NotNormalErr) {
		t.Fatalf("a spec update that is not in normal form: err = %v, want %v", err, deployments.NotNormalErr)
	}
	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("refused writes wrote: block %d, was %d", after, before)
	}

	created, err := h.deploymentsCreate(ctx, &deploymentCreateRequest{SpaceID: 1, Name: "api", Scheduling: cfg.Deployment.Scheduling, Spec: unclean})
	if err != nil || !slices.Equal(created.Deployment.Spec.Container().Runtime.OverrideCommand, []string{"nginx", "-g"}) {
		t.Fatalf("the create in normal form = %+v, %v, want the command without its surrounding space", created, err)
	}
	updated, err := h.deploymentsUpdate(ctx, &deploymentUpdateRequest{DeploymentID: cfg.Deployment.ID, Update: deploymentUpdateOneof{Spec: &specUpdate{Spec: unclean}}})
	if err != nil || !slices.Equal(updated.Deployment.Spec.Container().Runtime.OverrideCommand, []string{"nginx", "-g"}) {
		t.Fatalf("the spec update in normal form = %+v, %v, want the command without its surrounding space", updated, err)
	}
}
