package values

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const plainValueType = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE

func ListPlainValues(q *pq.Queries) []*pq.PlainValueEvent {
	return erru.Must(q.ListPlainValueEvents(context.Background()))
}

func GetPlainValue(q *pq.Queries, plainValueID uint64) (*pq.PlainValueEvent, bool) {
	row, err := q.GetPlainValueEvent(context.Background(), plainValueID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, false
	}
	if err != nil {
		panic(err)
	}
	return row, true
}

type PlainValueVersion struct {
	PlainValueID uint64
	Key          string
	SpaceID      uint64
	Version      uint32
	Value        string
	CreatedAt    int64
}

func GetPlainValueVersion(q *pq.Queries, ref apigen.ValueRef) (PlainValueVersion, bool) {
	j, err := q.GetPlainValueVersionJoined(context.Background(), ref)
	if errors.Is(err, sql.ErrNoRows) {
		return PlainValueVersion{}, false
	}
	if err != nil {
		panic(fmt.Sprintf("GetPlainValueVersionJoined: %v", err))
	}
	return PlainValueVersion{
		PlainValueID: j.PlainValue.ID, Key: j.PlainValue.Key, SpaceID: j.PlainValue.SpaceID,
		Version: j.Version.ValueVersion, Value: j.Version.Value, CreatedAt: j.Version.Meta.Acceptance.Time,
	}, true
}

func ResolvePlainValues(q *pq.Queries, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	out := make(map[apigen.ValueRef]string, len(refs))
	for _, ref := range refs {
		if !ref.Valid() {
			return nil, errors.New("plain value id and version are required")
		}
		if _, ok := out[ref]; ok {
			continue
		}
		version, ok := GetPlainValueVersion(q, ref)
		if !ok {
			return nil, fmt.Errorf("plain value not found: %s", ref)
		}
		out[ref] = version.Value
	}
	return out, nil
}
