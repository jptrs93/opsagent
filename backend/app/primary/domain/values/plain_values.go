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
	Author       int64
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
		Version: j.Version.ValueVersion, Value: j.Version.Value, CreatedAt: j.Version.EventTime, Author: j.Version.Author,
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

func plainValueWrite(meta pq.EventMeta, id uint64, createdTime int64, valueVersion uint32, c apigen.PlainValue) (*pq.PlainValueEvent, pq.Mutation) {
	event := &pq.PlainValueEvent{PlainValueID: id, Seq: meta.GlobalSeq, Author: meta.Author, CreatedTime: createdTime, EventTime: meta.EventTime, ValueVersion: valueVersion, Value: c}
	return event, pq.PlainValueMutation(meta, id, c)
}

func CreatePlainValue(store *state.Service, key string, spaceID, directoryID uint64, author int64, value string) (*pq.PlainValueEvent, error) {
	if !ValidName(key) {
		return nil, ErrNameInvalid
	}
	ctx := context.Background()
	space := nodes.NormalizedUserSpaceID(spaceID)
	now := nowMillis()
	var created *pq.PlainValueEvent
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		created, m = plainValueWrite(WriteMeta(u.Seq, now, author, apigen.AuthzVerb_AUTHZ_VERB_CREATE), id, now, 1,
			apigen.PlainValue{Fs: apigen.PlainValueFs{Key: key, DirectoryID: DirectoryRef(dirID)}, SpaceID: space, Value: value})
		return q.Apply(ctx, u, m)
	}); err != nil {
		return nil, err
	}
	return created, nil
}

func AppendPlainValueVersion(store *state.Service, plainValueID uint64, value string, author int64, updateDeployments bool, expected []apigen.DeploymentExpectedSeq) (*pq.PlainValueEvent, []uint64, error) {
	ctx := context.Background()
	var written *pq.PlainValueEvent
	insert := func(q *pq.Queries, seq, now int64) (uint32, []pq.Mutation, error) {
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
		written, m = plainValueWrite(WriteMeta(seq, now, author, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), cur.PlainValue.ID, cur.PlainValue.CreatedTime, version, next)
		return version, []pq.Mutation{m}, nil
	}
	updatedDeployments, err := SetVersionedValueWithDeploymentUpdates(store, PlainValueReference, plainValueID, updateDeployments, expected, author, insert, nil)
	if err != nil {
		return nil, nil, err
	}
	return written, updatedDeployments, nil
}

func RenamePlainValue(store *state.Service, plainValueID uint64, newKey string) (*pq.PlainValueEvent, error) {
	if !ValidName(newKey) {
		return nil, ErrNameInvalid
	}
	ctx := logu.AddTag(context.Background(), "Values")
	var current *pq.PlainValueEvent
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		current, m = plainValueWrite(WriteMeta(u.Seq, nowMillis(), 0, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), cur.PlainValue.ID, cur.PlainValue.CreatedTime, cur.Version.ValueVersion, next)
		return q.Apply(ctx, u, m)
	}); err != nil {
		return nil, err
	}
	return current, nil
}

func MovePlainVaultDirectory(store *state.Service, plainValueID, newDirectoryID uint64) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return q.Apply(ctx, u, pq.PlainValueMutation(WriteMeta(u.Seq, nowMillis(), 0, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), cur.PlainValue.ID, next))
	})
}

func MovePlainValueSpace(store *state.Service, plainValueID, newSpaceID, newDirectoryID uint64, author int64, inlockValidate func(*pq.Queries) error) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		if inlockValidate != nil {
			if err := inlockValidate(q); err != nil {
				return err
			}
		}
		cur, err := currentPlainValue(ctx, q, plainValueID)
		if err != nil {
			return err
		}
		spaceID := nodes.NormalizedUserSpaceID(newSpaceID)
		if spaceID == cur.PlainValue.SpaceID && newDirectoryID == cur.PlainValue.DirectoryID {
			return nil
		}
		if newDirectoryID != 0 {
			dir, err := GetDirectory(ctx, q, newDirectoryID)
			if err != nil {
				return err
			}
			if dir.SpaceID != spaceID {
				return ErrDirectoryNotFound
			}
		}
		if err := requireNameFree(ctx, q, spaceID, newDirectoryID, cur.PlainValue.Key, plainValueType, cur.PlainValue.ID); err != nil {
			return err
		}
		next := pq.PlainValueEntity(cur.PlainValue, cur.Version)
		next.Fs.DirectoryID, next.SpaceID = DirectoryRef(newDirectoryID), spaceID
		return q.Apply(ctx, u, pq.PlainValueMutation(WriteMeta(u.Seq, nowMillis(), author, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), cur.PlainValue.ID, next))
	})
}

func DeletePlainValue(store *state.Service, plainValueID uint64, inlockValidate func(*pq.Queries) error) (*pq.PlainValueEvent, error) {
	ctx := context.Background()
	var deleted *pq.PlainValueEvent
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return q.Apply(ctx, u, pq.DeleteMutation(WriteMeta(u.Seq, nowMillis(), 0, apigen.AuthzVerb_AUTHZ_VERB_DELETE), plainValueType, cur.PlainValue.ID))
	})
	if err != nil {
		return nil, err
	}
	return deleted, nil
}
