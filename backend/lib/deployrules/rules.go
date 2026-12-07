package deployrules

import (
	"net/http"
	"reflect"

	"github.com/jptrs93/opsagent/backend/apigen"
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
// create.
func CheckShape(d *apigen.Deployment) error {
	if d.ID == 0 {
		if err := checkCreate(d); err != nil {
			return err
		}
	}
	if err := ValidateDeployment(d); err != nil {
		return err
	}
	_, err := ValidateSpecWithResolvers(&d.Spec, anyValue{}, anyValue{}, anyValue{})
	return RefersToNothing(d, err)
}

// checkCreate is the rules of a create that read the request alone: a write
// states no volume. No deployment is in space 0, which a value law states.
func checkCreate(d *apigen.Deployment) error {
	if d.VolumeID.Present {
		return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_VOLUME_ID_STATED, VolumeIDNotAllowedErr)
	}
	return nil
}

// The places of the fields that the rules of a change name.
var (
	atName              = apigen.At{}.F(2)
	atSpace             = apigen.At{}.F(3)
	atVersion           = apigen.At{}.F(4).F(1).Alt(1).F(3)
	atNodes             = apigen.At{}.F(5).F(2).Alt(1).F(1)
	atRestartGeneration = apigen.At{}.F(5).F(3)
	atVolume            = apigen.At{}.F(6)
)

// CheckChange is the rules of a create or an update that read the deployment
// before and after it and no other entity. existing is nil in a create.
func CheckChange(existing, updated *apigen.DeploymentRecord) error {
	if existing == nil {
		return checkCreate(&updated.Deployment)
	}
	before, after := &existing.Deployment, &updated.Deployment
	if after.VolumeID != before.VolumeID {
		return apigen.Breaks(apigen.LawDeploymentFixedAfterCreation, VolumeIDFixedErr, atVolume)
	}
	if after.SpaceID != before.SpaceID {
		return apigen.Breaks(apigen.LawDeploymentFixedAfterCreation, SpaceFixedErr, atSpace)
	}
	if after.PlacementNodeID() != before.PlacementNodeID() {
		return apigen.Breaks(apigen.LawDedicatedNodesSchedulingFixedAfterCreation,
			InvalidConfigErrf("scheduling.dedicatedNodes.nodes: the node cannot be changed after creation"), atNodes)
	}
	if after.Name != before.Name {
		return apigen.Breaks(apigen.LawDeploymentFixedAfterCreation, InvalidConfigErrf("name: the name cannot be changed after creation"), atName)
	}
	if updated.WorkloadRunning() && updated.WorkloadVersion() == "" {
		return apigen.Breaks(apigen.LawDeploymentRunningNeedsVersion, InvalidConfigErrf("deployment has no version to start; set a target version"), atVersion)
	}
	if restarts := after.Scheduling.RestartGeneration; restarts != before.Scheduling.RestartGeneration {
		if restarts != before.Scheduling.RestartGeneration+1 {
			return apigen.Breaks(apigen.LawSchedulingRestartMovesByOne,
				InvalidConfigErrf("scheduling.restartGeneration: a restart moves the generation by one"), atRestartGeneration)
		}
		if !existing.WorkloadRunning() {
			return apigen.Breaks(apigen.LawSchedulingRestartNeedsRunning, InvalidConfigErrf("deployment is not running"), atRestartGeneration)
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
