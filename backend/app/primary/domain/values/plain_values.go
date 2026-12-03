package values

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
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

func currentPlainValue(ctx context.Context, q *pq.Queries, plainValueID uint64) (pq.PlainValueVersionJoined, error) {
	c, err := q.GetPlainValueRowByID(ctx, plainValueID)
	if errors.Is(err, sql.ErrNoRows) {
		return pq.PlainValueVersionJoined{}, ErrNotFound
	}
	if err != nil {
		return pq.PlainValueVersionJoined{}, err
	}
	v, err := q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: c.ID, Version: c.ValueVersion})
	if err != nil {
		return pq.PlainValueVersionJoined{}, err
	}
	return pq.PlainValueVersionJoined{PlainValue: c, Version: v}, nil
}

// plainValueWrite is the view of a plain value a write makes, and the
// mutation of that write. The view takes its metadata once the mutation is
// applied.
func plainValueWrite(kind apigen.MutationKind, id uint64, valueVersion uint32, c apigen.PlainValue) (*pq.PlainValueEvent, pq.Mutation) {
	c.ID = id
	return &pq.PlainValueEvent{PlainValueID: id, ValueVersion: valueVersion, Value: c}, pq.PlainValueMutation(kind, id, c)
}

func CreatePlainValue(store *state.Engine, key string, spaceID, directoryID uint64, author apigen.Author, value string) (*pq.PlainValueEvent, error) {
	if !ValidName(key) {
		return nil, ErrNameInvalid
	}
	ctx := context.Background()
	space := nodes.NormalizedUserSpaceID(spaceID)
	var created *pq.PlainValueEvent
	if err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		dirID, err := ResolveDirectory(ctx, q, space, directoryID)
		if err != nil {
			return err
		}
		if err := requireNameFree(ctx, q, space, dirID, key, 0, 0); err != nil {
			return err
		}
		id, err := q.NextEntityID(ctx, plainValueType)
		if err != nil {
			return err
		}
		var m pq.Mutation
		created, m = plainValueWrite(pq.Create, id, 1,
			apigen.PlainValue{Fs: apigen.PlainValueFs{Key: key, DirectoryID: DirectoryRef(dirID)}, SpaceID: space, Value: value})
		created.Meta = b.Apply(ctx, m)[0].Metadata
		return nil
	}); err != nil {
		return nil, err
	}
	return created, nil
}

func AppendPlainValueVersion(store *state.Engine, plainValueID uint64, value string, author apigen.Author, updateDeployments bool, expected []apigen.DeploymentExpectedBlockSeq) (*pq.PlainValueEvent, []uint64, error) {
	ctx := context.Background()
	var written *pq.PlainValueEvent
	insert := func(q *pq.Queries) (uint32, []pq.Mutation, error) {
		cur, err := currentPlainValue(ctx, q, plainValueID)
		if err != nil {
			return 0, nil, err
		}
		if cur.Version.Value == value {
			written = pq.PlainValueEventOf(cur)
			return cur.Version.ValueVersion, nil, nil
		}
		next := pq.PlainValueEntity(cur.PlainValue, cur.Version)
		next.Value = value
		version := cur.Version.ValueVersion + 1
		var m pq.Mutation
		written, m = plainValueWrite(pq.Update, cur.PlainValue.ID, version, next)
		return version, []pq.Mutation{m}, nil
	}
	updatedDeployments, md, err := SetVersionedValueWithDeploymentUpdates(store, PlainValueReference, plainValueID, updateDeployments, expected, author, insert, nil)
	if err != nil {
		return nil, nil, err
	}
	if md != nil {
		written.Meta = *md
	}
	return written, updatedDeployments, nil
}

func RenamePlainValue(store *state.Engine, author apigen.Author, plainValueID uint64, newKey string) (*pq.PlainValueEvent, error) {
	if !ValidName(newKey) {
		return nil, ErrNameInvalid
	}
	ctx := logu.AddTag(context.Background(), "Values")
	var current *pq.PlainValueEvent
	if err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		cur, err := currentPlainValue(ctx, q, plainValueID)
		if err != nil {
			return err
		}
		current = pq.PlainValueEventOf(cur)
		if cur.PlainValue.Key == newKey {
			return nil
		}
		if err := requireNameFree(ctx, q, cur.PlainValue.SpaceID, cur.PlainValue.DirectoryID, newKey, plainValueType, cur.PlainValue.ID); err != nil {
			return err
		}
		next := pq.PlainValueEntity(cur.PlainValue, cur.Version)
		next.Fs.Key = newKey
		slog.InfoContext(ctx, fmt.Sprintf("renamed plain value %d from %s to %s", plainValueID, cur.PlainValue.Key, newKey))
		var m pq.Mutation
		current, m = plainValueWrite(pq.Update, cur.PlainValue.ID, cur.Version.ValueVersion, next)
		current.Meta = b.Apply(ctx, m)[0].Metadata
		return nil
	}); err != nil {
		return nil, err
	}
	return current, nil
}

func MovePlainVaultDirectory(store *state.Engine, author apigen.Author, plainValueID, newDirectoryID uint64) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		cur, err := currentPlainValue(ctx, q, plainValueID)
		if err != nil {
			return err
		}
		if cur.PlainValue.DirectoryID == newDirectoryID {
			return nil
		}
		if newDirectoryID != 0 {
			dir, err := GetDirectory(ctx, q, newDirectoryID)
			if err != nil {
				return err
			}
			if dir.SpaceID != cur.PlainValue.SpaceID {
				return ErrSpaceMoveUnsupported
			}
		}
		if err := requireNameFree(ctx, q, cur.PlainValue.SpaceID, newDirectoryID, cur.PlainValue.Key, plainValueType, cur.PlainValue.ID); err != nil {
			return err
		}
		next := pq.PlainValueEntity(cur.PlainValue, cur.Version)
		next.Fs.DirectoryID = DirectoryRef(newDirectoryID)
		b.Apply(ctx, pq.PlainValueMutation(pq.Update, cur.PlainValue.ID, next))
		return nil
	})
}

func MovePlainValue(store *state.Engine, move ValueMove, directoryID uint64) (*MovePlan, error) {
	move.Type = PlainValueReference
	move.DestSpace = nodes.NormalizedUserSpaceID(move.DestSpace)
	return MoveValue(store, move, func(ctx context.Context, q *pq.Queries) (*ValueSource, error) {
		cur, err := currentPlainValue(ctx, q, move.SourceID)
		if err != nil {
			return nil, err
		}
		refusals, err := DestinationRefusals(ctx, q, move.DestSpace, directoryID, cur.PlainValue.Key)
		if err != nil {
			return nil, err
		}
		return &ValueSource{SpaceID: cur.PlainValue.SpaceID, Version: cur.Version.ValueVersion, Key: cur.PlainValue.Key, Refusals: refusals, Clone: func(cloneID uint64) (pq.Mutation, error) {
			clone := pq.PlainValueEntity(cur.PlainValue, cur.Version)
			clone.Fs.DirectoryID, clone.SpaceID = DirectoryRef(directoryID), move.DestSpace
			return pq.PlainValueMutation(pq.Create, cloneID, clone), nil
		}}, nil
	})
}

func DeletePlainValue(store *state.Engine, author apigen.Author, plainValueID uint64, inlockValidate func(*pq.Queries) error) (*pq.PlainValueEvent, error) {
	ctx := context.Background()
	var deleted *pq.PlainValueEvent
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		if inlockValidate != nil {
			if err := inlockValidate(q); err != nil {
				return err
			}
		}
		cur, err := currentPlainValue(ctx, q, plainValueID)
		if err != nil {
			return err
		}
		deleted = pq.PlainValueEventOf(cur)
		b.Apply(ctx, pq.DeleteMutation(plainValueType, cur.PlainValue.ID))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return deleted, nil
}
