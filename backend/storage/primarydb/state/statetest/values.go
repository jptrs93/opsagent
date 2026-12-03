package statetest

import (
	"context"
	"encoding/hex"
	"sort"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// ValueVersion is one version of a secret, a plain value or an asset. Author
// is the user who wrote it, and 0 when the author is not a user.
type ValueVersion struct {
	Ref           apigen.ValueRef
	Version       uint32
	SpaceID       uint64
	Author        uint64
	BlockSeq      int64
	CreatedAt     time.Time
	Value, Sha256 string
	SizeBytes     int64
}

type valueEvent struct {
	id           uint64
	valueVersion uint32
	meta         apigen.WriteMetadata
	spaceID      uint64
	value, sha   string
	size         int64
}

func projectValue(value any) valueEvent {
	switch e := value.(type) {
	case *pq.SecretEvent:
		return valueEvent{id: e.SecretID, valueVersion: e.ValueVersion, meta: e.Meta, spaceID: e.Value.SpaceID}
	case *pq.PlainValueEvent:
		return valueEvent{id: e.PlainValueID, valueVersion: e.ValueVersion, meta: e.Meta, spaceID: e.Value.SpaceID, value: e.Value.Value}
	case *pq.AssetEvent:
		return projectValue(*e)
	case pq.AssetEvent:
		return valueEvent{id: e.AssetID, valueVersion: e.ValueVersion, meta: e.Meta, spaceID: e.Value.SpaceID, sha: hex.EncodeToString(e.Value.Sha256), size: int64(e.Value.SizeBytes)}
	default:
		panic("not a value event")
	}
}

// valueHistory lists every version row of the value up to the value version
// of the given event, oldest first, straight from the version tables.
func valueHistory(s *state.Engine, value any) []valueEvent {
	target := projectValue(value)
	if s == nil {
		return []valueEvent{target}
	}
	ctx := context.Background()
	q := s.Queries()
	var events []valueEvent
	add := func(e valueEvent) {
		if e.id == target.id && e.valueVersion <= target.valueVersion {
			events = append(events, e)
		}
	}
	switch value.(type) {
	case *pq.SecretEvent:
		for _, v := range erru.Must(q.ListSecretVersions(ctx)) {
			add(valueEvent{id: v.SecretID, valueVersion: v.ValueVersion, meta: v.Meta, spaceID: target.spaceID})
		}
	case *pq.PlainValueEvent:
		for _, v := range erru.Must(q.ListPlainValueVersions(ctx)) {
			add(valueEvent{id: v.PlainValueID, valueVersion: v.ValueVersion, meta: v.Meta, spaceID: target.spaceID, value: v.Value})
		}
	default:
		for _, v := range erru.Must(q.ListAssetVersions(ctx)) {
			add(valueEvent{id: v.AssetID, valueVersion: v.ValueVersion, meta: v.Meta, spaceID: target.spaceID, sha: v.Sha256, size: v.SizeBytes})
		}
	}
	if len(events) == 0 {
		events = append(events, target)
	}
	sort.Slice(events, func(i, j int) bool { return events[i].valueVersion < events[j].valueVersion })
	return events
}

// ValueVersions returns the value versions of a secret, plain value, or asset as
// of the given event, newest first. Ref is the (entity id, value version)
// pair; SpaceID is the entity's current space.
func ValueVersions(s *state.Engine, value any) []*ValueVersion {
	var out []*ValueVersion
	for _, e := range valueHistory(s, value) {
		out = append(out, &ValueVersion{Ref: apigen.ValueRef{ID: e.id, Version: e.valueVersion}, Version: e.valueVersion, SpaceID: e.spaceID, Author: e.meta.Authorship.User(), BlockSeq: e.meta.BlockSeq(), CreatedAt: time.UnixMilli(e.meta.Acceptance.Time), Value: e.value, Sha256: e.sha, SizeBytes: e.size})
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Version > out[j].Version })
	return out
}

func LatestValue(s *state.Engine, value any) *ValueVersion {
	return ValueVersions(s, value)[0]
}
