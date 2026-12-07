package state

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"sort"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func refOutsideSpace(valueSpace, spaceID uint64) bool {
	return valueSpace == laws.SystemSpaceID || valueSpace != spaceID && valueSpace != laws.DefaultSpaceID
}

// StagedValue is a value version that a write is about to make.
type StagedValue struct {
	Type    apigen.CoreEntityType
	Ref     apigen.ValueRef
	SpaceID uint64
	Key     string
}

// Staged is the value versions a write is about to make. A pin on one of
// them is read from it and not from a row.
type Staged []StagedValue

func (s Staged) at(t apigen.CoreEntityType, ref apigen.ValueRef) (StagedValue, bool) {
	for _, v := range s {
		if v.Type == t && v.Ref == ref {
			return v, true
		}
	}
	return StagedValue{}, false
}

// stagedClone is the clone a move is about to write, at its first version.
func stagedClone(c *StagedClone) Staged {
	if c == nil {
		return nil
	}
	return Staged{{Type: c.Type, Ref: apigen.ValueRef{ID: c.ID, Version: 1}, SpaceID: c.SpaceID, Key: c.Key}}
}

// validateRefSpaces checks that every value a spec pins is in the
// deployment's space or the global space, from the rows as they are under the
// write lock and from the value versions the write stages. Secret values are
// never loaded.
func validateRefSpaces(ctx context.Context, q *pq.Queries, spec *apigen.DeploymentSpec, spaceID uint64, staged Staged) error {
	cfg := &apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: *spec}}
	for _, ref := range runtimeinputs.SecretRefs(cfg) {
		key, space := "", uint64(0)
		if v, ok := staged.at(apigen.CoreEntityType_CORE_ENTITY_SECRET, ref); ok {
			key, space = v.Key, v.SpaceID
		} else {
			joined, err := q.GetSecretVersionJoined(ctx, ref)
			if errors.Is(err, sql.ErrNoRows) {
				return missingPin(ctx, q, secretT, ref, deployrules.InvalidConfigErrf("unknown secret %s", ref), pinsAt(spec, secretT, ref.ID, ref.Version))
			}
			if err != nil {
				return err
			}
			key, space = joined.Secret.Key, joined.Secret.SpaceID
		}
		if refOutsideSpace(space, spaceID) {
			e := deployrules.SecretRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Secret %q lives in space %d and cannot be referenced from a deployment in space %d", key, space, spaceID)
			return apigen.Breaks(apigen.LawDeploymentPinnedValuesInReach, e, fieldOf(pinsAt(spec, secretT, ref.ID, ref.Version), 1)...)
		}
	}
	for _, ref := range runtimeinputs.PlainValueRefs(cfg) {
		key, space := "", uint64(0)
		if v, ok := staged.at(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref); ok {
			key, space = v.Key, v.SpaceID
		} else {
			joined, err := q.GetPlainValueVersionJoined(ctx, ref)
			if errors.Is(err, sql.ErrNoRows) {
				return missingPin(ctx, q, plainValueT, ref, deployrules.InvalidConfigErrf("unknown plain value %s", ref), pinsAt(spec, plainValueT, ref.ID, ref.Version))
			}
			if err != nil {
				return err
			}
			key, space = joined.PlainValue.Key, joined.PlainValue.SpaceID
		}
		if refOutsideSpace(space, spaceID) {
			e := deployrules.PlainValueRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Plain value %q lives in space %d and cannot be referenced from a deployment in space %d", key, space, spaceID)
			return apigen.Breaks(apigen.LawDeploymentPinnedValuesInReach, e, fieldOf(pinsAt(spec, plainValueT, ref.ID, ref.Version), 1)...)
		}
	}
	for _, ref := range runtimeinputs.RequiredAssetRefs(cfg) {
		key, space := "", uint64(0)
		if v, ok := staged.at(apigen.CoreEntityType_CORE_ENTITY_ASSET, ref.Ref); ok {
			key, space = v.Key, v.SpaceID
		} else {
			version, err := q.GetAssetVersionJoined(ctx, ref.Ref)
			if errors.Is(err, sql.ErrNoRows) {
				return missingPin(ctx, q, assetT, ref.Ref, deployrules.InvalidConfigErrf("asset %s not found", ref.Ref), pinsAt(spec, assetT, ref.Ref.ID, ref.Ref.Version))
			}
			if err != nil {
				return err
			}
			key, space = version.Asset.Key, version.Asset.SpaceID
		}
		if refOutsideSpace(space, spaceID) {
			e := deployrules.AssetRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Asset %q lives in space %d and cannot be referenced from a deployment in space %d", key, space, spaceID)
			return apigen.Breaks(apigen.LawDeploymentPinnedValuesInReach, e, fieldOf(pinsAt(spec, assetT, ref.Ref.ID, ref.Ref.Version), 1)...)
		}
	}
	return nil
}

var versionExists = map[apigen.CoreEntityType]apigen.Law{
	secretT:     apigen.LawSecretRefVersionExists,
	plainValueT: apigen.LawPlainValueRefVersionExists,
	assetT:      apigen.LawAssetRefVersionExists,
}

// missingPin is the refusal of a pin that no row answers: a reference to an
// entity that does not exist, or the law that the entity has the version. at
// is the places of the pin.
func missingPin(ctx context.Context, q *pq.Queries, t apigen.CoreEntityType, ref apigen.ValueRef, cause error, at []apigen.At) error {
	var err error
	switch t {
	case secretT:
		_, err = q.GetSecretRowByID(ctx, ref.ID)
	case plainValueT:
		_, err = q.GetPlainValueRowByID(ctx, ref.ID)
	default:
		_, err = q.GetAssetRowByID(ctx, ref.ID)
	}
	if !rowFound(err) {
		return apigen.NoAccess(view, kindOfValue[t], cause, fieldOf(at, 1)...)
	}
	return apigen.Breaks(versionExists[t], cause, fieldOf(at, 2)...)
}

// unresolved is the refusal cause of the rules of a spec with its class,
// when a pin of the deployment is the reason: the first pin that neither a
// row nor a staged value answers. A cause with a class keeps it.
func unresolved(q *pq.Queries, d *apigen.Deployment, staged Staged, cause error) error {
	var access *apigen.AccessError
	if errors.As(cause, &access) {
		return cause
	}
	resolver := stagedValues{queryResolver{q}, staged}
	for _, pin := range d.Pins() {
		found := false
		switch pin.Type {
		case secretT:
			found = resolver.SecretVersionExists(pin.Ref)
		case plainValueT:
			_, found = resolver.ResolvePlainValue(pin.Ref)
		default:
			found = resolver.rows.AssetVersionExists(pin.Ref)
		}
		if !found {
			return missingPin(context.Background(), q, pin.Type, pin.Ref, cause, []apigen.At{pin.At})
		}
	}
	return cause
}

// Referencing returns the non-deleted deployments referencing any of ids,
// with refs extracting one kind's referenced ids from a config.
func Referencing(live LiveState, ids map[uint64]struct{}, refs func(*apigen.DeploymentRecord) []uint64) []*apigen.DeploymentRecord {
	var out []*apigen.DeploymentRecord
	for _, cfg := range live.Deployments {
		for _, id := range refs(cfg) {
			if _, ok := ids[id]; ok {
				out = append(out, cfg)
				break
			}
		}
	}
	return out
}

func UsesAddressID(live LiveState, ids map[uint64]struct{}) bool {
	return len(Referencing(live, ids, deployrules.AddressRefIDs)) > 0
}

// RefDetails renders "deployment <space> / <node> / <name>" lines
// for every deployment pinning one of ids — the human-readable half of the
// reference_in_use refusal.
func RefDetails(ctx context.Context, q *pq.Queries, live LiveState, ids map[uint64]struct{}, refs func(*apigen.DeploymentRecord) []uint64) []string {
	return Details(ctx, q, live, Referencing(live, ids, refs))
}

// Details renders the "deployment <space> / <node> / <name>" line of each
// deployment.
func Details(ctx context.Context, q *pq.Queries, live LiveState, cfgs []*apigen.DeploymentRecord) []string {
	if len(cfgs) == 0 {
		return nil
	}
	spaces := map[uint64]string{}
	rows, err := q.ListSpaces(ctx)
	if err != nil {
		panic(err)
	}
	for _, space := range rows {
		spaces[space.ID] = space.Name
	}
	nodes := map[uint64]string{}
	for _, node := range live.Nodes {
		nodes[node.ID] = node.Name
	}
	details := make([]string, 0, len(cfgs))
	for _, cfg := range cfgs {
		space := spaces[cfg.Deployment.SpaceID]
		if space == "" {
			space = fmt.Sprintf("space %d", cfg.Deployment.SpaceID)
		}
		node := nodes[cfg.Deployment.PlacementNodeID()]
		if node == "" {
			node = fmt.Sprintf("node %d", cfg.Deployment.PlacementNodeID())
		}
		details = append(details, "deployment "+space+" / "+node+" / "+cfg.Deployment.Name)
	}
	sort.Strings(details)
	return details
}
