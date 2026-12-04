package deployments

import (
	"context"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var NotNormalErr = apigen.NewApiErr(
	"The deployment is not in normal form: a path that is not clean, a key or an argument with surrounding space, or a version on a stopped deployment whose source changed",
	"deployment_not_normal", http.StatusBadRequest)

// anyValue resolves every reference of a spec, so that the rules of a spec
// that read no value can run with no lookup.
type anyValue struct{}

func (anyValue) GetAssetVersionRef(ref apigen.ValueRef) (assets.AssetVersionRef, bool) {
	return assets.AssetVersionRef{Ref: ref}, true
}
func (anyValue) MetaByRef(apigen.ValueRef) (secrets.Meta, bool)   { return secrets.Meta{}, true }
func (anyValue) ResolvePlainValue(apigen.ValueRef) (string, bool) { return "", true }

// CheckShape is the rules of a deployment that read the body alone: no
// other entity, and no version before it. A deployment with no id is a
// create. The spec of a system deployment is written by the primary and is
// not checked here.
func CheckShape(d *apigen.Deployment) error {
	if d.ID == 0 {
		if err := checkCreate(d); err != nil {
			return err
		}
	}
	if err := validateDeployment(d); err != nil {
		return err
	}
	if internaldeploy.IsInternalIdentity(d.SpaceID, d.Name) {
		return nil
	}
	_, err := ValidateSpecWithResolvers(&d.Spec, anyValue{}, anyValue{}, anyValue{})
	return err
}

func checkCreate(d *apigen.Deployment) error {
	if d.SpaceID == internaldeploy.SpaceID {
		return SystemSpaceErr()
	}
	if d.VolumeID.Present {
		return VolumeIDNotAllowedErr
	}
	if internaldeploy.IsInternalIdentity(d.SpaceID, d.Name) {
		return InvalidConfigErrf("opendeploy system deployment identity is internal-only")
	}
	return nil
}

// CheckChange is the rules of an update that read the deployment before and
// after it and no other entity.
func CheckChange(existing, updated *apigen.DeploymentRecord) error {
	before, after := &existing.Deployment, &updated.Deployment
	if after.VolumeID != before.VolumeID {
		return VolumeIDFixedErr
	}
	if after.SpaceID != before.SpaceID {
		return SpaceFixedErr
	}
	if after.PlacementNodeID() != before.PlacementNodeID() {
		return InvalidConfigErrf("scheduling.dedicatedNodes.nodes: the node cannot be changed after creation")
	}
	if after.Name != before.Name {
		return InvalidConfigErrf("name: the name cannot be changed after creation")
	}
	if err := validateInternalSpecUnchanged(existing, updated); err != nil {
		return err
	}
	if internaldeploy.IsSelfConfig(existing) && !updated.WorkloadRunning() {
		return InvalidConfigErrf("the opendeploy system deployment cannot be stopped")
	}
	if updated.WorkloadRunning() && updated.WorkloadVersion() == "" {
		return InvalidConfigErrf("deployment has no version to start; set a target version")
	}
	if restarts := after.Scheduling.RestartGeneration; restarts != before.Scheduling.RestartGeneration {
		if restarts != before.Scheduling.RestartGeneration+1 {
			return InvalidConfigErrf("scheduling.restartGeneration: a restart moves the generation by one")
		}
		if internaldeploy.IsSelfConfig(existing) {
			return InvalidConfigErrf("the opendeploy system deployment cannot be restarted")
		}
		if !existing.WorkloadRunning() {
			return InvalidConfigErrf("deployment is not running")
		}
	}
	return nil
}

// specKept reports whether the spec of updated is the spec of existing but
// for its workload version.
func specKept(existing *apigen.DeploymentRecord, spec *apigen.DeploymentSpec) bool {
	base, err := cloneDeploymentSpec(&existing.Deployment.Spec)
	if err != nil {
		return false
	}
	if err := base.SetWorkloadVersion(spec.WorkloadVersion()); err != nil {
		return false
	}
	return pq.DeploymentSpecsEqual(base, spec)
}

// Normal is the deployment d in the form a write states it, with existing
// the version before it and nil in a create: the spec as ValidateSpec
// returns it, and no workload version on a stopped deployment whose version
// source changed. A spec that differs from the one before it in its
// workload version alone is taken as it is, so a certificate that expired
// since does not refuse a stop. A pin on a plain value version of staged
// resolves.
func (s *Service) Normal(existing *apigen.DeploymentRecord, d *apigen.Deployment, staged Staged) (*apigen.Deployment, error) {
	updated := &apigen.DeploymentRecord{Deployment: *d}
	if existing != nil && specKept(existing, &d.Spec) {
		spec, err := cloneDeploymentSpec(&d.Spec)
		if err != nil {
			return nil, InvalidConfigErrf("spec is invalid: %v", err)
		}
		updated.Deployment.Spec = *spec
	} else {
		resolver := queryResolver{s.Store.Queries()}
		spec, err := ValidateSpecWithResolvers(&d.Spec, resolver, s.Secrets, stagedPlainValues{resolver, staged})
		if err != nil {
			return nil, err
		}
		updated.Deployment.Spec = *spec
	}
	if existing != nil && !updated.WorkloadRunning() && !sameDesiredVersionSource(&existing.Deployment.Spec, &updated.Deployment.Spec) {
		if err := updated.SetWorkloadState("", false); err != nil {
			return nil, InvalidConfigErrf("spec: %v", err)
		}
	}
	return &updated.Deployment, nil
}

// VerifySource asks the repository of a running Nix deployment for the
// commit it would build, when the write starts it or changes what it builds.
func (s *Service) VerifySource(ctx context.Context, existing, updated *apigen.DeploymentRecord) error {
	spec := &updated.Deployment.Spec
	if !updated.WorkloadRunning() || nixSource(spec) == nil {
		return nil
	}
	if existing != nil && existing.WorkloadRunning() && updated.WorkloadVersion() == existing.WorkloadVersion() &&
		sameNixBuildConfig(nixSource(&existing.Deployment.Spec), nixSource(spec)) {
		return nil
	}
	return verifyRunningNixSource(s.GitVersions, ctx, spec)
}

// Among is the entities the rules of a deployment read, in the state a
// write would leave.
type Among struct {
	Live           nodes.LiveState
	DomainPolicies []apigen.SpaceDomainPolicy
	SpaceName      string
	Staged         Staged
}

type stagedPlainValues struct {
	rows   queryResolver
	staged Staged
}

func (r stagedPlainValues) ResolvePlainValue(ref apigen.ValueRef) (string, bool) {
	if _, ok := r.staged.at(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref); ok {
		return "", true
	}
	return r.rows.ResolvePlainValue(ref)
}

// CheckAmong is the rules of a create or an update that read other
// entities. existing is nil in a create. The laws of the identity, the
// volume and the placement of a deployment are not among them.
func (s *Service) CheckAmong(ctx context.Context, q *pq.Queries, among Among, existing, updated *apigen.DeploymentRecord) error {
	dep := &updated.Deployment
	if err := IngressDomainsAllowed(among.DomainPolicies, among.SpaceName, dep); err != nil {
		return err
	}
	if existing != nil {
		return updateRules(ctx, q, among.Live, s.reservations(), existing, updated, among.Staged)
	}
	if among.Live.Nodes[dep.PlacementNodeID()] == nil {
		return InvalidConfigErrf("node is not registered")
	}
	if err := validateNodeNotDraining(among.Live, updated, nil); err != nil {
		return err
	}
	return specRules(ctx, q, among.Live, s.reservations(), dep, among.Staged)
}

// CheckDelete is the rules of a delete. live is the state the write would
// leave, and holds the instances of the deployment.
func (s *Service) CheckDelete(ctx context.Context, q *pq.Queries, live nodes.LiveState, existing *apigen.DeploymentRecord) error {
	statuses := []apigen.InstanceStatus{}
	for _, entry := range live.Scheduled {
		if entry.Instance.Deployment.DeploymentID == existing.Deployment.ID {
			statuses = append(statuses, entry.Status.Value)
		}
	}
	if internaldeploy.IsInternalConfig(existing) {
		if !canDeleteStaleDisconnectedSystemDeployment(s.Cluster, s.PrimaryNodeID, existing) {
			return InvalidConfigErrf("opendeploy system deployment is internal-only")
		}
	} else if !canDeleteDeployment(s.Cluster, s.PrimaryNodeID, existing, statuses) {
		return InvalidConfigErrf("deployment must be stopped before deletion")
	}
	ids := IDSet([]uint64{existing.Deployment.ID})
	if details := RefDetails(ctx, q, live, ids, AddressRefIDs); len(details) > 0 {
		return ReferenceInUseDetailErr("Deployment address", details)
	}
	if details := RefDetails(ctx, q, live, ids, CrossDeploymentMountSourceIDs); len(details) > 0 {
		return ReferenceInUseDetailErr("Deployment volume", details)
	}
	return nil
}
