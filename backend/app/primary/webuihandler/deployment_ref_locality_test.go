package webuihandler

import (
	"errors"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func isRefOutsideSpaceErr(err error, want apigen.ApiErr) bool {
	var apiErr apigen.ApiErr
	return errors.As(err, &apiErr) && apiErr.InternalErr == want.InternalErr
}

func plainValueEnvSpec(image string, ref apigen.ValueRef) apigen.DeploymentSpec {
	spec := remoteDeploymentSpec(image, hostNetworking())
	spec.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{
		"ENDPOINT": plainValueEnv(ref),
	}
	return spec
}

func assetMountSpec(image string, ref apigen.ValueRef) apigen.DeploymentSpec {
	spec := remoteDeploymentSpec(image, hostNetworking())
	spec.Workload.Value.Container.Runtime.AssetMounts = []apigen.AssetMount{{
		Asset: apigen.AssetRef{AssetID: ref.ID, Version: ref.Version}, ContainerPath: "/etc/app.conf", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY,
	}}
	return spec
}

func addressEnvSpec(image string, deploymentID, spaceID uint64) apigen.DeploymentSpec {
	spec := remoteDeploymentSpec(image, hostNetworking())
	spec.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{
		"API_ADDR": addressEnv(deploymentID, spaceID),
	}
	return spec
}

func crossMountSpec(image string, sourceDeploymentID uint64) apigen.DeploymentSpec {
	spec := remoteDeploymentSpec(image, hostNetworking())
	spec.Workload.Value.Container.Runtime.CrossDeploymentMounts = []apigen.CrossDeploymentMount{{
		DeploymentID: sourceDeploymentID, ContainerPath: "/mnt/shared", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY,
	}}
	return spec
}

func TestDeploymentRefsScopedToOwnOrGlobalSpace(t *testing.T) {
	h, node := newSecretLocalityHandler(t)
	prod, err := nodes.CreateSpace(h.Store, "prod", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	globalConfig, err := values.CreatePlainValue(h.Store, "global-endpoint", nodes.DefaultSpaceID, 0, h.Store.Self(), "https://global")
	if err != nil {
		t.Fatalf("creating global config: %v", err)
	}
	prodConfig, err := values.CreatePlainValue(h.Store, "prod-endpoint", prod.ID, 0, h.Store.Self(), "https://prod")
	if err != nil {
		t.Fatalf("creating prod config: %v", err)
	}

	create := func(name string, spaceID uint64, ref apigen.ValueRef) (*apigen.DeploymentRecord, error) {
		return h.deploymentsCreate(apigen.Context{}, &apigen.DeploymentCreateRequest{
			SpaceID: spaceID, Name: name,
			Scheduling: apigen.DedicatedScheduling(false, node.ID),
			Spec:       plainValueEnvSpec("nginx", ref),
		})
	}

	if _, err := create("own-space", prod.ID, statetest.ValueVersions(h.Store, prodConfig)[0].Ref); err != nil {
		t.Fatalf("own-space config ref rejected: %v", err)
	}
	if _, err := create("global-ref", prod.ID, statetest.ValueVersions(h.Store, globalConfig)[0].Ref); err != nil {
		t.Fatalf("global config ref rejected: %v", err)
	}
	if _, err := create("global-deploy", nodes.DefaultSpaceID, statetest.ValueVersions(h.Store, prodConfig)[0].Ref); !isRefOutsideSpaceErr(err, deployments.PlainValueRefOutsideSpaceErr) {
		t.Fatalf("global deployment with prod config err = %v, want %v", err, deployments.PlainValueRefOutsideSpaceErr)
	}
}

func TestDeploymentAssetRefsScopedToOwnOrGlobalSpace(t *testing.T) {
	h, node := newSecretLocalityHandler(t)
	prod, err := nodes.CreateSpace(h.Store, "prod", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	h.Assets = testAssetStore(t, h)
	globalAsset, err := createTestAsset(h, apigen.Context{}, "global.conf", nodes.DefaultSpaceID, 0, []byte("g"))
	if err != nil {
		t.Fatalf("creating global asset: %v", err)
	}
	prodAsset, err := createTestAsset(h, apigen.Context{}, "prod.conf", prod.ID, 0, []byte("p"))
	if err != nil {
		t.Fatalf("creating prod asset: %v", err)
	}

	create := func(name string, spaceID uint64, ref apigen.ValueRef) (*apigen.DeploymentRecord, error) {
		return h.deploymentsCreate(apigen.Context{}, &apigen.DeploymentCreateRequest{
			SpaceID: spaceID, Name: name,
			Scheduling: apigen.DedicatedScheduling(false, node.ID),
			Spec:       assetMountSpec("nginx", ref),
		})
	}

	if _, err := create("own-space", prod.ID, assetEventRef(prodAsset)); err != nil {
		t.Fatalf("own-space asset ref rejected: %v", err)
	}
	if _, err := create("global-ref", prod.ID, assetEventRef(globalAsset)); err != nil {
		t.Fatalf("global asset ref rejected: %v", err)
	}
	if _, err := create("global-deploy", nodes.DefaultSpaceID, assetEventRef(prodAsset)); !isRefOutsideSpaceErr(err, deployments.AssetRefOutsideSpaceErr) {
		t.Fatalf("global deployment with prod asset err = %v, want %v", err, deployments.AssetRefOutsideSpaceErr)
	}
}

func TestDeploymentAddressRefsScopedToOwnOrGlobalSpace(t *testing.T) {
	h, node := newSecretLocalityHandler(t)
	prod, err := nodes.CreateSpace(h.Store, "prod", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	staging, err := nodes.CreateSpace(h.Store, "staging", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	globalSpec := remoteDeploymentSpec("api", virtualNetworking())
	globalTarget := createTestDeployment(h.Store, "primary", nodes.DefaultSpaceID, "global-api", &globalSpec)
	prodSpec := remoteDeploymentSpec("api", virtualNetworking())
	prodTarget := createTestDeployment(h.Store, "primary", prod.ID, "prod-api", &prodSpec)

	create := func(name string, spaceID uint64, target *apigen.DeploymentRecord) (*apigen.DeploymentRecord, error) {
		return h.deploymentsCreate(apigen.Context{}, &apigen.DeploymentCreateRequest{
			SpaceID: spaceID, Name: name,
			Scheduling: apigen.DedicatedScheduling(false, node.ID),
			Spec:       addressEnvSpec("nginx", target.Deployment.ID, target.Deployment.SpaceID),
		})
	}

	if _, err := create("own-space", prod.ID, prodTarget); err != nil {
		t.Fatalf("own-space address ref rejected: %v", err)
	}
	if _, err := create("global-ref", staging.ID, globalTarget); err != nil {
		t.Fatalf("global address ref rejected: %v", err)
	}
	if _, err := create("staging-deploy", staging.ID, prodTarget); err == nil {
		t.Fatal("staging deployment with prod address ref accepted, want error")
	}
}

func TestDeploymentCrossMountSourcesScopedToOwnOrGlobalSpace(t *testing.T) {
	h, node := newSecretLocalityHandler(t)
	prod, err := nodes.CreateSpace(h.Store, "prod", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	staging, err := nodes.CreateSpace(h.Store, "staging", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	globalSpec := remoteDeploymentSpec("db", hostNetworking())
	globalSource := createTestDeployment(h.Store, "primary", nodes.DefaultSpaceID, "global-db", &globalSpec)
	prodSpec := remoteDeploymentSpec("db", hostNetworking())
	prodSource := createTestDeployment(h.Store, "primary", prod.ID, "prod-db", &prodSpec)

	create := func(name string, spaceID, sourceID uint64) (*apigen.DeploymentRecord, error) {
		return h.deploymentsCreate(apigen.Context{}, &apigen.DeploymentCreateRequest{
			SpaceID: spaceID, Name: name,
			Scheduling: apigen.DedicatedScheduling(false, node.ID),
			Spec:       crossMountSpec("nginx", sourceID),
		})
	}

	if _, err := create("own-space", prod.ID, prodSource.Deployment.ID); err != nil {
		t.Fatalf("own-space mount source rejected: %v", err)
	}
	if _, err := create("global-ref", staging.ID, globalSource.Deployment.ID); err != nil {
		t.Fatalf("global mount source rejected: %v", err)
	}
	if _, err := create("staging-deploy", staging.ID, prodSource.Deployment.ID); err == nil {
		t.Fatal("staging deployment mounting prod source accepted, want error")
	}
}

func TestDeploymentSpaceMoveRevalidatesRefLocality(t *testing.T) {
	h, node := newSecretLocalityHandler(t)
	prod, err := nodes.CreateSpace(h.Store, "prod", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	staging, err := nodes.CreateSpace(h.Store, "staging", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	prodConfig, err := values.CreatePlainValue(h.Store, "prod-endpoint", prod.ID, 0, h.Store.Self(), "https://prod")
	if err != nil {
		t.Fatalf("creating prod config: %v", err)
	}
	referrer, err := h.deploymentsCreate(apigen.Context{}, &apigen.DeploymentCreateRequest{
		SpaceID: prod.ID, Name: "web",
		Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec:       plainValueEnvSpec("nginx", statetest.ValueVersions(h.Store, prodConfig)[0].Ref),
	})
	if err != nil {
		t.Fatalf("creating referencing deployment: %v", err)
	}
	if _, err := h.deploymentsMove(apigen.Context{}, &apigen.DeploymentMoveRequest{
		DeploymentID: referrer.Deployment.ID, ExpectedBlockSeq: referrer.BlockSeq(), SpaceID: staging.ID,
	}); !isRefOutsideSpaceErr(err, deployments.PlainValueRefOutsideSpaceErr) {
		t.Fatalf("move with prod config ref err = %v, want %v", err, deployments.PlainValueRefOutsideSpaceErr)
	}

	sourceSpec := remoteDeploymentSpec("db", hostNetworking())
	source := createTestDeployment(h.Store, "primary", prod.ID, "db", &sourceSpec)
	mounterSpec := crossMountSpec("nginx", source.Deployment.ID)
	mounter := createTestDeployment(h.Store, "primary", prod.ID, "mounter", &mounterSpec)
	mounters, _ := moveReferrers(t, h, apigen.Context{}, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, source.Deployment.ID, staging.ID)
	if len(mounters) != 1 || mounters[0].DeploymentID != mounter.Deployment.ID {
		t.Fatalf("referrers = %+v, want the mounter %d", mounters, mounter.Deployment.ID)
	}
	if _, err := h.deploymentsMove(apigen.Context{}, &apigen.DeploymentMoveRequest{
		DeploymentID: source.Deployment.ID, ExpectedBlockSeq: source.BlockSeq(), SpaceID: staging.ID, ReferencingDeployments: mounters,
	}); !errors.Is(err, values.MoveReferencesOutsideSpaceErr) {
		t.Fatalf("mounted source move to staging err = %v, want %v", err, values.MoveReferencesOutsideSpaceErr)
	}
	moved, err := h.deploymentsMove(apigen.Context{}, &apigen.DeploymentMoveRequest{
		DeploymentID: source.Deployment.ID, ExpectedBlockSeq: source.BlockSeq(), SpaceID: nodes.DefaultSpaceID, ReferencingDeployments: mounters,
	})
	if err != nil {
		t.Fatalf("mounted source move to global: %v", err)
	}
	mounts := h.deploymentByID(mounter.Deployment.ID).Deployment.Spec.Container().Runtime.CrossDeploymentMounts
	if len(mounts) != 1 || mounts[0].DeploymentID != moved.Deployment.ID {
		t.Fatalf("mounts after the move = %+v, want the clone %d", mounts, moved.Deployment.ID)
	}
}

func assetEventRef(e *pq.AssetEvent) apigen.ValueRef {
	return apigen.ValueRef{ID: e.AssetID, Version: e.ValueVersion}
}
