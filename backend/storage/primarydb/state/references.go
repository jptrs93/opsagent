package state

import (
	"errors"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

var ErrInvalidReferencingDeployments = errors.New("invalid referencing deployments")
var ErrReferencingDeploymentsChanged = errors.New("referencing deployments changed")

// ReferenceType is the kind of entity a deployment spec references.
type ReferenceType uint8

const (
	SecretReference ReferenceType = iota + 1
	PlainValueReference
	AssetReference
	DeploymentReference
)

// EntityType is the entity type a reference of this kind names.
func (t ReferenceType) EntityType() apigen.CoreEntityType {
	switch t {
	case SecretReference:
		return apigen.CoreEntityType_CORE_ENTITY_SECRET
	case PlainValueReference:
		return apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	case AssetReference:
		return apigen.CoreEntityType_CORE_ENTITY_ASSET
	case DeploymentReference:
		return apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	}
	return apigen.CoreEntityType_CORE_ENTITY_UNSPECIFIED
}

// reference is one place in a deployment spec that names another entity. It
// points into the spec, so a write through it changes the spec.
type reference struct {
	id *uint64
	// version is the pinned value version. It is nil for a reference to a
	// deployment.
	version *uint32
	// space is the space an Address reference carries beside the id. It is nil
	// everywhere else.
	space *uint64
	// env marks an env var. A value set rolls these and no other reference.
	env bool
}

// references lists every reference of one kind in a spec: env vars, the
// ingress certificate of a secret, asset mounts, and for a deployment the
// Address env vars and the cross-deployment mounts.
func references(spec *apigen.DeploymentSpec, t ReferenceType) []reference {
	var out []reference
	container := spec.Container()
	if container != nil {
		for _, value := range container.Runtime.EnvVars {
			switch v := value.Value; {
			case t == SecretReference && v.Secret != nil:
				out = append(out, reference{id: &v.Secret.Secret.SecretID, version: &v.Secret.Secret.Version, env: true})
			case t == PlainValueReference && v.PlainValue != nil:
				out = append(out, reference{id: &v.PlainValue.PlainValue.PlainValueID, version: &v.PlainValue.PlainValue.Version, env: true})
			case t == AssetReference && v.Asset != nil:
				out = append(out, reference{id: &v.Asset.Asset.AssetID, version: &v.Asset.Asset.Version, env: true})
			case t == DeploymentReference && v.Address != nil:
				out = append(out, reference{id: &v.Address.DeploymentID, space: &v.Address.SpaceID, env: true})
			}
		}
		if t == AssetReference {
			for i := range container.Runtime.AssetMounts {
				mount := &container.Runtime.AssetMounts[i]
				out = append(out, reference{id: &mount.Asset.AssetID, version: &mount.Asset.Version})
			}
		}
		if t == DeploymentReference {
			for i := range container.Runtime.CrossDeploymentMounts {
				out = append(out, reference{id: &container.Runtime.CrossDeploymentMounts[i].DeploymentID})
			}
		}
	}
	if t == SecretReference {
		for _, route := range spec.Networking.Ingress {
			https := route.Config.Value.Https
			if https == nil || !https.CertSource.Present {
				continue
			}
			if secret := https.CertSource.Value.Value.Secret; secret != nil {
				out = append(out, reference{id: &secret.Secret.SecretID, version: &secret.Secret.Version})
			}
		}
	}
	return out
}

// References reports whether a spec references the entity anywhere.
func References(spec *apigen.DeploymentSpec, t ReferenceType, id uint64) bool {
	return slices.ContainsFunc(references(spec, t), func(r reference) bool { return *r.id == id })
}

// PinsOtherVersion reports whether a spec pins a version of the value other
// than version.
func PinsOtherVersion(spec *apigen.DeploymentSpec, t ReferenceType, id uint64, version uint32) bool {
	return slices.ContainsFunc(references(spec, t), func(r reference) bool {
		return *r.id == id && r.version != nil && *r.version != version
	})
}

// ReferenceTarget is what a rewritten reference names: the entity, the value
// version it pins, and for an Address reference the space of the deployment.
type ReferenceTarget struct {
	ID      uint64
	Version uint32
	SpaceID uint64
}

// RewriteReferences replaces every reference to from with to, in every place
// a spec can reference an entity of that kind. It reports whether the spec
// changed.
func RewriteReferences(spec *apigen.DeploymentSpec, t ReferenceType, from uint64, to ReferenceTarget) bool {
	return rewriteReferences(spec, t, from, to, false)
}

func rewriteReferences(spec *apigen.DeploymentSpec, t ReferenceType, from uint64, to ReferenceTarget, envOnly bool) bool {
	changed := false
	for _, r := range references(spec, t) {
		if *r.id != from || (envOnly && !r.env) {
			continue
		}
		if *r.id != to.ID {
			*r.id, changed = to.ID, true
		}
		if r.version != nil && *r.version != to.Version {
			*r.version, changed = to.Version, true
		}
		if r.space != nil && *r.space != to.SpaceID {
			*r.space, changed = to.SpaceID, true
		}
	}
	return changed
}

// RenameReferences replaces the id of every reference to from with to. It
// leaves what a reference states beside the id: the version it pins, and the
// space of an address.
func RenameReferences(spec *apigen.DeploymentSpec, t ReferenceType, from, to uint64) {
	for _, r := range references(spec, t) {
		if *r.id == from {
			*r.id = to
		}
	}
}

// RepinEnv moves the env vars of a spec that reference the value to version,
// and reports whether the spec changed. No other reference is touched.
func RepinEnv(spec *apigen.DeploymentSpec, referenceType ReferenceType, stableID uint64, version uint32) bool {
	return rewriteReferences(spec, referenceType, stableID, ReferenceTarget{ID: stableID, Version: version}, true)
}
