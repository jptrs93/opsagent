package deployrules

import (
	"fmt"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
)

var ReferenceInUseErr = apigen.NewApiErr("Referenced value is still in use", "reference_in_use", 400)

// ReferenceInUseDetailErr is ReferenceInUseErr with a display message naming
// what still pins the value, e.g. "Secret still in use: referenced by
// deployment global / dev-machine / api". ApiErr.Is matches on the internal
// code, so errors.Is against the bare sentinel still holds.
func ReferenceInUseDetailErr(subject string, details []string) error {
	if len(details) == 0 {
		return ReferenceInUseErr
	}
	const maxShown = 5
	if len(details) > maxShown {
		details = append(details[:maxShown:maxShown], fmt.Sprintf("%d more", len(details)-maxShown))
	}
	return apigen.NewApiErr(
		subject+" still in use: referenced by "+strings.Join(details, "; "),
		ReferenceInUseErr.InternalErr,
		ReferenceInUseErr.Code,
	)
}

// The deployment-side scans below extract the referenced entity ids with the
// same collectors the engine uses to fetch runtime inputs (plus AddressRefIDs,
// which has no engine collector because addresses are not fetched). Delete
// protection therefore cannot lag behind what a runner would actually
// resolve — the env-only scan this replaced missed ingress cert secrets.

func SecretRefIDs(cfg *apigen.DeploymentRecord) []uint64 {
	return valueRefIDs(runtimeinputs.SecretRefs(cfg))
}

func PlainValueRefIDs(cfg *apigen.DeploymentRecord) []uint64 {
	return valueRefIDs(runtimeinputs.PlainValueRefs(cfg))
}

func AssetRefIDs(cfg *apigen.DeploymentRecord) []uint64 {
	refs := runtimeinputs.RequiredAssetRefs(cfg)
	ids := make([]uint64, 0, len(refs))
	for _, ref := range refs {
		ids = append(ids, ref.Ref.ID)
	}
	return ids
}

func valueRefIDs(refs []apigen.ValueRef) []uint64 {
	ids := make([]uint64, 0, len(refs))
	for _, ref := range refs {
		ids = append(ids, ref.ID)
	}
	return ids
}

func AddressRefIDs(cfg *apigen.DeploymentRecord) []uint64 {
	container := cfg.Deployment.Spec.Container()
	if container == nil {
		return nil
	}
	var ids []uint64
	for _, value := range container.Runtime.EnvVars {
		if value.Value.Address != nil {
			ids = append(ids, value.Value.Address.DeploymentID)
		}
	}
	return ids
}

func CrossDeploymentMountSourceIDs(cfg *apigen.DeploymentRecord) []uint64 {
	container := cfg.Deployment.Spec.Container()
	if container == nil {
		return nil
	}
	var ids []uint64
	for _, mount := range container.Runtime.CrossDeploymentMounts {
		ids = append(ids, mount.DeploymentID)
	}
	return ids
}

func IDSet(ids []uint64) map[uint64]struct{} {
	out := make(map[uint64]struct{}, len(ids))
	for _, id := range ids {
		out[id] = struct{}{}
	}
	return out
}
