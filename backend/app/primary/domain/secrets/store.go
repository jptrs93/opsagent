package secrets

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func keyslotOf(k apigen.SecretKeyslot) Keyslot {
	slot := Keyslot{ID: k.ID, SMKVersion: k.SmkVersion, WrappedSMK: k.WrappedSmk, Nonce: k.Nonce}
	switch w := k.Wrapping.Value; {
	case w.MachineKey != nil:
		slot.Kind, slot.NodeID = slotMachine, w.MachineKey.NodeID
	case w.RecoveryCode != nil:
		slot.Kind, slot.KDFSalt = slotRecovery, w.RecoveryCode.KdfSalt
	}
	return slot
}

func (k Keyslot) entity() apigen.SecretKeyslot {
	out := apigen.SecretKeyslot{ID: k.ID, SmkVersion: k.SMKVersion, WrappedSmk: k.WrappedSMK, Nonce: k.Nonce}
	if k.Kind == slotRecovery {
		out.Wrapping = apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{RecoveryCode: &apigen.RecoveryCode{KdfSalt: k.KDFSalt}}}
	} else {
		out.Wrapping = apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{MachineKey: &apigen.MachineKey{NodeID: k.NodeID}}}
	}
	return out
}

func listKeyslots(q *pq.Queries) []Keyslot {
	rows := erru.Must(q.ListSecretKeyslots(context.Background()))
	out := make([]Keyslot, 0, len(rows))
	for _, r := range rows {
		out = append(out, keyslotOf(r))
	}
	return out
}

func writeKeyslot(store *state.Engine, k Keyslot, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		kind := pq.Create
		if existing, ok := findSlot(listKeyslots(q), k.Kind, k.NodeID); ok {
			kind = pq.Update
			k.ID = existing.ID
		} else {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT)
			if err != nil {
				return err
			}
			k.ID = id
		}
		b.Apply(ctx, pq.SecretKeyslotMutation(kind, k.entity()))
		return nil
	})
}

func recordOf(j pq.SecretVersionJoined) Record {
	return Record{
		SecretID: j.Secret.ID, Key: j.Secret.Key, Version: j.Version.ValueVersion, SpaceID: j.Secret.SpaceID,
		SMKVersion: j.Version.SmkVersion, Ciphertext: j.Version.Ciphertext, Nonce: j.Version.Nonce, CreatedAt: j.Version.Meta.Acceptance.Time,
	}
}

func ListVersionRecords(q *pq.Queries) []Record {
	rows := erru.Must(q.ListSecretVersionJoined(context.Background()))
	out := make([]Record, 0, len(rows))
	for _, r := range rows {
		out = append(out, recordOf(r))
	}
	return out
}

func List(q *pq.Queries) []*pq.SecretEvent {
	rows := erru.Must(q.ListSecretRows(context.Background()))
	out := make([]*pq.SecretEvent, 0, len(rows))
	for _, r := range rows {
		out = append(out, pq.SecretEventOf(r))
	}
	return out
}

func Get(q *pq.Queries, secretID uint64) (*pq.SecretEvent, bool) {
	row, err := q.GetSecretRowByID(context.Background(), secretID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, false
	}
	if err != nil {
		panic(err)
	}
	return pq.SecretEventOf(row), true
}

func IDByName(q *pq.Queries, spaceID uint64, name string) (uint64, bool) {
	return idByNameInSpace(q, nodes.NormalizedUserSpaceID(spaceID), name)
}

func IDByNameInSpace(q *pq.Queries, spaceID uint64, name string) (uint64, bool) {
	return idByNameInSpace(q, spaceID, name)
}

func idByNameInSpace(q *pq.Queries, spaceID uint64, name string) (uint64, bool) {
	n, err := q.LookupValueKey(context.Background(), spaceID, 0, name)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, false
	}
	if err != nil {
		panic(fmt.Sprintf("LookupValueKey: %v", err))
	}
	if n.Kind != apigen.CoreEntityType_CORE_ENTITY_SECRET {
		return 0, false
	}
	return n.ID, true
}

// GetVersion returns the event view of one secret value version.
func GetVersion(q *pq.Queries, ref apigen.ValueRef) (*pq.SecretEvent, bool) {
	j, err := q.GetSecretVersionJoined(context.Background(), ref)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, false
	}
	if err != nil {
		panic(err)
	}
	return pq.SecretVersionEventOf(j), true
}

type current struct {
	pq.SecretVersionJoined
}

func (c current) entity() apigen.Secret { return pq.SecretEntity(c.Secret, c.Version) }

func currentSecret(ctx context.Context, q *pq.Queries, secretID uint64) (current, error) {
	s, err := q.GetSecretRowByID(ctx, secretID)
	if errors.Is(err, sql.ErrNoRows) {
		return current{}, values.ErrNotFound
	}
	if err != nil {
		return current{}, err
	}
	v, err := q.GetSecretVersion(ctx, apigen.ValueRef{ID: s.ID, Version: s.ValueVersion})
	if err != nil {
		return current{}, err
	}
	return current{pq.SecretVersionJoined{Secret: s, Version: v}}, nil
}

func sealedEntity(s apigen.Secret, sealed SealedValue) apigen.Secret {
	s.Sealed = apigen.Some(apigen.SealedSecret{SmkVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce})
	return s
}

func CreateWithVersion(store *state.Engine, name string, spaceID, directoryID uint64, author apigen.Author, seal SealFunc) (Record, error) {
	if !values.ValidName(name) {
		return Record{}, values.ErrNameInvalid
	}
	ctx := context.Background()
	var record Record
	if err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		dirID, err := values.ResolveDirectory(ctx, q, spaceID, directoryID)
		if err != nil {
			return err
		}
		if taken, err := values.NameTaken(ctx, q, spaceID, dirID, name, 0, 0); err != nil {
			return err
		} else if taken {
			return values.ErrAlreadyExists
		}
		id, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET)
		if err != nil {
			return err
		}
		sealed, err := seal(id)
		if err != nil {
			return err
		}
		record = Record{
			SecretID: id, Key: name, Version: 1, SpaceID: spaceID,
			SMKVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce,
		}
		entity := sealedEntity(apigen.Secret{Fs: apigen.SecretFs{Key: name, DirectoryID: values.DirectoryRef(dirID)}, SpaceID: spaceID}, sealed)
		record.CreatedAt = b.Apply(ctx, pq.SecretMutation(pq.Create, id, entity))[0].Metadata.Acceptance.Time
		return nil
	}); err != nil {
		return Record{}, err
	}
	return record, nil
}

func appendVersionWithDeploymentUpdates(store *state.Engine, secretID uint64, author apigen.Author, seal SealFunc, updateDeployments bool, expected []apigen.DeploymentExpectedBlockSeq, afterCommit func(Record)) (Record, []uint64, error) {
	ctx := context.Background()
	var record Record
	insert := func(q *pq.Queries) (uint32, []pq.Mutation, error) {
		cur, err := currentSecret(ctx, q, secretID)
		if err != nil {
			return 0, nil, err
		}
		sealed, err := seal(secretID)
		if err != nil {
			return 0, nil, err
		}
		entity := sealedEntity(cur.entity(), sealed)
		next := cur.Version.ValueVersion + 1
		record = Record{
			SecretID: secretID, Key: cur.Secret.Key, Version: next, SpaceID: cur.Secret.SpaceID,
			SMKVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce,
		}
		return next, []pq.Mutation{pq.SecretMutation(pq.Update, cur.Secret.ID, entity)}, nil
	}
	updatedDeployments, md, err := values.SetVersionedValueWithDeploymentUpdates(store, values.SecretReference, secretID, updateDeployments, expected, author, insert, nil)
	if err != nil {
		return Record{}, nil, err
	}
	record.CreatedAt = md.Acceptance.Time
	if afterCommit != nil {
		afterCommit(record)
	}
	return record, updatedDeployments, nil
}

// InternalWrite is a write that rides in the operation that writes an
// internal secret. Check is its validation and runs before anything is
// written. Apply runs after the secret is written and receives its reference,
// which is zero when a delete found no secret; it rejects nothing.
type InternalWrite struct {
	Check func(ctx context.Context, q *pq.Queries) error
	Apply func(ctx context.Context, q *pq.Queries, b *state.Block, ref apigen.ValueRef)
}

func setInternal(store *state.Engine, name string, seal SealFunc, w InternalWrite) (Record, error) {
	if !values.ValidName(name) {
		return Record{}, values.ErrNameInvalid
	}
	ctx := context.Background()
	var record Record
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		if w.Check != nil {
			if err := w.Check(ctx, q); err != nil {
				return err
			}
		}
		entity := apigen.Secret{Fs: apigen.SecretFs{Key: name}, SpaceID: systemSpaceID}
		kind := pq.Create
		version := uint32(1)
		id, exists := idByNameInSpace(q, systemSpaceID, name)
		if exists {
			cur, err := currentSecret(ctx, q, id)
			if err != nil {
				return err
			}
			entity, kind, version = cur.entity(), pq.Update, cur.Version.ValueVersion+1
		} else {
			var err error
			if id, err = q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET); err != nil {
				return err
			}
		}
		sealed, err := seal(id)
		if err != nil {
			return err
		}
		record = Record{
			SecretID: id, Key: name, Version: version, SpaceID: systemSpaceID,
			SMKVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce,
		}
		record.CreatedAt = b.Apply(ctx, pq.SecretMutation(kind, id, sealedEntity(entity, sealed)))[0].Metadata.Acceptance.Time
		if w.Apply != nil {
			w.Apply(ctx, q, b, record.ref())
		}
		return nil
	})
	return record, err
}

func deleteInternal(store *state.Engine, name string, w InternalWrite) (uint64, error) {
	ctx := context.Background()
	var id uint64
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		if w.Check != nil {
			if err := w.Check(ctx, q); err != nil {
				return err
			}
		}
		var ref apigen.ValueRef
		var exists bool
		if id, exists = idByNameInSpace(q, systemSpaceID, name); exists {
			cur, err := currentSecret(ctx, q, id)
			if err != nil {
				return err
			}
			ref = apigen.ValueRef{ID: id, Version: cur.Version.ValueVersion}
			b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SECRET, id))
		}
		if w.Apply != nil {
			w.Apply(ctx, q, b, ref)
		}
		return nil
	})
	return id, err
}

// renameSecret renames a secret. It refuses a new name that is reserved in
// the secret's space.
func renameSecret(store *state.Engine, author apigen.Author, secretID uint64, newName string) error {
	if !values.ValidName(newName) {
		return values.ErrNameInvalid
	}
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		cur, err := currentSecret(ctx, q, secretID)
		if err != nil {
			return err
		}
		if cur.Secret.Key == newName {
			return nil
		}
		if IsInternal(cur.Secret.SpaceID, newName) {
			return ErrReservedName
		}
		if taken, err := values.NameTaken(ctx, q, cur.Secret.SpaceID, cur.Secret.DirectoryID, newName, apigen.CoreEntityType_CORE_ENTITY_SECRET, cur.Secret.ID); err != nil {
			return err
		} else if taken {
			return values.ErrAlreadyExists
		}
		entity := cur.entity()
		entity.Fs.Key = newName
		b.Apply(ctx, pq.SecretMutation(pq.Update, cur.Secret.ID, entity))
		return nil
	})
}

func MoveDirectory(store *state.Engine, author apigen.Author, secretID, newDirectoryID uint64) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		cur, err := currentSecret(ctx, q, secretID)
		if err != nil {
			return err
		}
		if cur.Secret.DirectoryID == newDirectoryID {
			return nil
		}
		if newDirectoryID != 0 {
			dir, err := values.GetDirectory(ctx, q, newDirectoryID)
			if err != nil {
				return err
			}
			if dir.SpaceID != cur.Secret.SpaceID {
				return values.ErrSpaceMoveUnsupported
			}
		}
		if taken, err := values.NameTaken(ctx, q, cur.Secret.SpaceID, newDirectoryID, cur.Secret.Key, apigen.CoreEntityType_CORE_ENTITY_SECRET, cur.Secret.ID); err != nil {
			return err
		} else if taken {
			return values.ErrAlreadyExists
		}
		entity := cur.entity()
		entity.Fs.DirectoryID = values.DirectoryRef(newDirectoryID)
		b.Apply(ctx, pq.SecretMutation(pq.Update, cur.Secret.ID, entity))
		return nil
	})
}

func moveSecret(store *state.Engine, move values.ValueMove, directoryID uint64, unlocked bool, reseal func(cur current, cloneID uint64) (SealedValue, error), committed *Record) (*values.MovePlan, error) {
	move.Type = values.SecretReference
	return values.MoveValue(store, move, func(ctx context.Context, q *pq.Queries) (*values.ValueSource, error) {
		cur, err := currentSecret(ctx, q, move.SourceID)
		if err != nil {
			return nil, err
		}
		src := &values.ValueSource{SpaceID: cur.Secret.SpaceID, Version: cur.Version.ValueVersion, Key: cur.Secret.Key}
		if cur.Secret.SpaceID == systemSpaceID {
			src.Refusals = append(src.Refusals, values.Refusal{Err: values.ErrSpaceMoveUnsupported})
		}
		if !unlocked {
			src.Refusals = append(src.Refusals, values.Refusal{Err: ErrLocked})
		}
		refusals, err := values.DestinationRefusals(ctx, q, move.DestSpace, directoryID, cur.Secret.Key)
		if err != nil {
			return nil, err
		}
		src.Refusals = append(src.Refusals, refusals...)
		src.Clone = func(cloneID uint64) (pq.Mutation, error) {
			sealed, err := reseal(cur, cloneID)
			if err != nil {
				return pq.Mutation{}, err
			}
			*committed = Record{
				SecretID: cloneID, Key: cur.Secret.Key, Version: 1, SpaceID: move.DestSpace,
				SMKVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce,
			}
			entity := sealedEntity(apigen.Secret{Fs: apigen.SecretFs{Key: cur.Secret.Key, DirectoryID: values.DirectoryRef(directoryID)}, SpaceID: move.DestSpace}, sealed)
			return pq.SecretMutation(pq.Create, cloneID, entity), nil
		}
		return src, nil
	})
}

func deleteSecret(store *state.Engine, author apigen.Author, secretID uint64, inlockValidate func(*pq.Queries) error) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		if inlockValidate != nil {
			if err := inlockValidate(q); err != nil {
				return err
			}
		}
		if _, err := currentSecret(ctx, q, secretID); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SECRET, secretID))
		return nil
	})
}
