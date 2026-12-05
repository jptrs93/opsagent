package deployrules

import (
	"net/http"
	"reflect"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
)

var NotNormalErr = apigen.NewApiErr(
	"The deployment is not in normal form: a path that is not clean, a key or an argument with surrounding space, or a version on a stopped deployment whose source changed",
	"deployment_not_normal", http.StatusBadRequest)

// anyValue resolves every reference of a spec, so that the rules of a spec
// that read no value can run with no lookup.
type anyValue struct{}

func (anyValue) AssetVersionExists(apigen.ValueRef) bool          { return true }
func (anyValue) SecretVersionExists(apigen.ValueRef) bool         { return true }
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
	if err := ValidateDeployment(d); err != nil {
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

// SpecKept reports whether the spec of updated is the spec of existing but
// for its workload version.
func SpecKept(existing *apigen.DeploymentRecord, spec *apigen.DeploymentSpec) bool {
	base, err := CloneSpec(&existing.Deployment.Spec)
	if err != nil {
		return false
	}
	if err := base.SetWorkloadVersion(spec.WorkloadVersion()); err != nil {
		return false
	}
	return SpecsEqual(base, spec)
}

// SpecsEqual reports whether two specs are the same once decoded.
func SpecsEqual(a, b *apigen.DeploymentSpec) bool {
	da, err := apigen.DecodeDeploymentSpec(a.Encode())
	if err != nil {
		panic(err)
	}
	db, err := apigen.DecodeDeploymentSpec(b.Encode())
	if err != nil {
		panic(err)
	}
	return reflect.DeepEqual(da, db)
}
