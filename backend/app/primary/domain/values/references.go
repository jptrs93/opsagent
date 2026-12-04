package values

import (
	"context"
	"errors"
	"fmt"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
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

// replaceDeploymentReferences is the pin rewrite of a value set: the env vars
// that reference the value are moved to version. No other reference is
// touched.
func replaceDeploymentReferences(spec *apigen.DeploymentSpec, referenceType ReferenceType, stableID uint64, version uint32) bool {
	return rewriteReferences(spec, referenceType, stableID, ReferenceTarget{ID: stableID, Version: version}, true)
}

// RepinEnv moves the env vars of a spec that reference the value to version,
// and reports whether the spec changed.
func RepinEnv(spec *apigen.DeploymentSpec, referenceType ReferenceType, stableID uint64, version uint32) bool {
	return replaceDeploymentReferences(spec, referenceType, stableID, version)
}

// ReferencesInEnv reports whether an env var of the spec references the
// value.
func ReferencesInEnv(spec *apigen.DeploymentSpec, referenceType ReferenceType, stableID uint64) bool {
	return deploymentUsesReferences(spec, referenceType, stableID)
}

func deploymentUsesReferences(spec *apigen.DeploymentSpec, referenceType ReferenceType, stableID uint64) bool {
	return slices.ContainsFunc(references(spec, referenceType), func(r reference) bool { return r.env && *r.id == stableID })
}

type deploymentReferenceUpdate struct {
	prev *apigen.DeploymentRecord
	def  *apigen.Deployment
}

// SetVersionedValueWithDeploymentUpdates writes a value version through
// insert, which returns the new value version and the mutations of that
// write (nil when it wrote nothing), then repoints the referencing deployments
// in the same write. It returns the ids of the deployments it repointed and
// the metadata of the first mutation of insert, nil when insert wrote
// nothing.
func SetVersionedValueWithDeploymentUpdates(
	store *state.Engine,
	referenceType ReferenceType,
	stableID uint64,
	updateDeployments bool,
	expected []apigen.DeploymentExpectedBlockSeq,
	author apigen.Author,
	insert func(q *pq.Queries) (uint32, []pq.Mutation, error),
	afterCommit func([]uint64),
) ([]uint64, *apigen.WriteMetadata, error) {
	ctx := context.Background()
	var updatedIDs []uint64
	var written *apigen.WriteMetadata
	if err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		updates, err := prepareDeploymentReferenceUpdates(ctx, q, referenceType, stableID, updateDeployments, expected)
		if err != nil {
			return err
		}
		newVersion, ms, err := insert(q)
		if err != nil {
			return err
		}
		inserted := len(ms)
		updatedIDs = make([]uint64, 0, len(updates))
		for _, update := range updates {
			def := update.def
			if !replaceDeploymentReferences(&def.Spec, referenceType, stableID, newVersion) {
				continue
			}
			next, _ := pq.BuildDeploymentUpdate(update.prev, def)
			updatedIDs = append(updatedIDs, next.ID)
			ms = append(ms, pq.DeploymentMutation(pq.Update, next))
		}
		applied := b.Apply(ctx, ms...)
		if inserted > 0 {
			written = &applied[0].Metadata
		}
		return nil
	}); err != nil {
		return nil, nil, err
	}
	if afterCommit != nil {
		afterCommit(updatedIDs)
	}
	return updatedIDs, written, nil
}

func prepareDeploymentReferenceUpdates(ctx context.Context, q *pq.Queries, referenceType ReferenceType, stableID uint64, updateDeployments bool, expected []apigen.DeploymentExpectedBlockSeq) ([]deploymentReferenceUpdate, error) {
	if !updateDeployments {
		if len(expected) != 0 {
			return nil, fmt.Errorf("%w: deployment list requires update flag", ErrInvalidReferencingDeployments)
		}
		return nil, nil
	}
	actual := make(map[uint64]deploymentReferenceUpdate)
	rows, err := q.ListActiveDeployments(ctx)
	if err != nil {
		return nil, err
	}
	for _, record := range rows {
		def, err := apigen.DecodeDeployment(record.Deployment.Encode())
		if err != nil {
			return nil, err
		}
		if !deploymentUsesReferences(&def.Spec, referenceType, stableID) {
			continue
		}
		actual[record.Deployment.ID] = deploymentReferenceUpdate{prev: record, def: def}
	}
	seen := make(map[uint64]struct{}, len(expected))
	for _, item := range expected {
		if item.DeploymentID == 0 || item.ExpectedBlockSeq < 0 {
			return nil, fmt.Errorf("%w: deployment id must be positive and expected block non-negative", ErrInvalidReferencingDeployments)
		}
		if _, duplicate := seen[item.DeploymentID]; duplicate {
			return nil, fmt.Errorf("%w: duplicate deployment id %d", ErrInvalidReferencingDeployments, item.DeploymentID)
		}
		seen[item.DeploymentID] = struct{}{}
		current, ok := actual[item.DeploymentID]
		if !ok || (item.ExpectedBlockSeq != 0 && current.prev.BlockSeq() > item.ExpectedBlockSeq) {
			return nil, fmt.Errorf("%w: deployment %d changed or no longer references value %d", ErrReferencingDeploymentsChanged, item.DeploymentID, stableID)
		}
	}
	if len(seen) != len(actual) {
		return nil, fmt.Errorf("%w: expected %d deployments, got %d", ErrReferencingDeploymentsChanged, len(actual), len(seen))
	}
	updates := make([]deploymentReferenceUpdate, 0, len(actual))
	for _, item := range expected {
		updates = append(updates, actual[item.DeploymentID])
	}
	return updates, nil
}
