package secrets

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"strings"
	"time"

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

func writeKeyslot(store *state.Service, k Keyslot, author int64) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		eventType := apigen.AuthzVerb_AUTHZ_VERB_CREATE
		if existing, ok := findSlot(listKeyslots(q), k.Kind, k.NodeID); ok {
			eventType = apigen.AuthzVerb_AUTHZ_VERB_UPDATE
			k.ID = existing.ID
		} else {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT)
			if err != nil {
				return err
			}
			k.ID = id
		}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: author, EventType: eventType}
		return q.Apply(ctx, u, pq.SecretKeyslotMutation(meta, k.entity()))
	})
}

func recordOf(j pq.SecretVersionJoined) Record {
	return Record{
		SecretID: j.Secret.ID, Key: j.Secret.Key, Version: j.Version.ValueVersion, SpaceID: j.Secret.SpaceID,
		SMKVersion: j.Version.SmkVersion, Ciphertext: j.Version.Ciphertext, Nonce: j.Version.Nonce, CreatedAt: j.Version.EventTime, Author: j.Version.Author,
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

func secretMutation(seq, now int64, author int64, verb apigen.AuthzVerb, id uint64, s apigen.Secret) pq.Mutation {
	return pq.SecretMutation(values.WriteMeta(seq, now, author, verb), id, s)
}

func sealedEntity(s apigen.Secret, sealed SealedValue) apigen.Secret {
	s.Sealed = apigen.Some(apigen.SealedSecret{SmkVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce})
	return s
}

func CreateWithVersion(store *state.Service, name string, spaceID, directoryID uint64, author int64, seal SealFunc) (Record, error) {
	if !values.ValidName(name) {
		return Record{}, values.ErrNameInvalid
	}
	ctx := context.Background()
	now := time.Now().UnixMilli()
	var record Record
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		dirID, err := values.ResolveDirectory(ctx, q, spaceID, directoryID)
		if err != nil {
			return err
		}
		if taken, err := values.NameTaken(ctx, q, spaceID, dirID, name, 0, 0); err != nil {
			return err
		} else if taken {
			return values.ErrAlreadyExists
		}
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET)
		if err != nil {
			return err
		}
		sealed, err := seal(id)
		if err != nil {
			return err
		}
		record = Record{
			SecretID: id, Key: name, Version: 1, SpaceID: spaceID,
			SMKVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce, CreatedAt: now, Author: author,
		}
		entity := sealedEntity(apigen.Secret{Fs: apigen.SecretFs{Key: name, DirectoryID: values.DirectoryRef(dirID)}, SpaceID: spaceID}, sealed)
		return q.Apply(ctx, u, secretMutation(u.Seq, now, author, apigen.AuthzVerb_AUTHZ_VERB_CREATE, id, entity))
	}); err != nil {
		return Record{}, err
	}
	return record, nil
}

func appendVersionWithDeploymentUpdates(store *state.Service, secretID uint64, author int64, seal SealFunc, updateDeployments bool, expected []apigen.DeploymentExpectedSeq, afterCommit func(Record)) (Record, []uint64, error) {
	ctx := context.Background()
	var record Record
	insert := func(q *pq.Queries, globalSeq, now int64) (uint32, []pq.Mutation, error) {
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
			SMKVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce, CreatedAt: now, Author: author,
		}
		return next, []pq.Mutation{secretMutation(globalSeq, now, author, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, cur.Secret.ID, entity)}, nil
	}
	updatedDeployments, err := values.SetVersionedValueWithDeploymentUpdates(store, values.SecretReference, secretID, updateDeployments, expected, author, insert, func(_ []uint64) {
		if afterCommit != nil {
			afterCommit(record)
		}
	})
	if err != nil {
		return Record{}, nil, err
	}
	return record, updatedDeployments, nil
}

// InternalWrite is a write that rides in the commit of an internal secret.
// Check runs under the write lock before anything is written. Apply runs
// after the secret is written and receives its reference, which is zero when
// a delete found no secret.
type InternalWrite struct {
	Check func(ctx context.Context, q *pq.Queries) error
	Apply func(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, ref apigen.ValueRef, now time.Time) error
}

func setInternal(store *state.Service, name string, seal SealFunc, w InternalWrite) (Record, error) {
	if !values.ValidName(name) {
		return Record{}, values.ErrNameInvalid
	}
	ctx := context.Background()
	now := time.Now()
	var record Record
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		if w.Check != nil {
			if err := w.Check(ctx, q); err != nil {
				return err
			}
		}
		entity := apigen.Secret{Fs: apigen.SecretFs{Key: name}, SpaceID: systemSpaceID}
		verb := apigen.AuthzVerb_AUTHZ_VERB_CREATE
		version := uint32(1)
		id, exists := idByNameInSpace(q, systemSpaceID, name)
		if exists {
			cur, err := currentSecret(ctx, q, id)
			if err != nil {
				return err
			}
			entity, verb, version = cur.entity(), apigen.AuthzVerb_AUTHZ_VERB_UPDATE, cur.Version.ValueVersion+1
		} else {
			var err error
			if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET); err != nil {
				return err
			}
		}
		sealed, err := seal(id)
		if err != nil {
			return err
		}
		record = Record{
			SecretID: id, Key: name, Version: version, SpaceID: systemSpaceID,
			SMKVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce, CreatedAt: now.UnixMilli(),
		}
		if err := q.Apply(ctx, u, secretMutation(u.Seq, now.UnixMilli(), 0, verb, id, sealedEntity(entity, sealed))); err != nil {
			return err
		}
		if w.Apply != nil {
			return w.Apply(ctx, q, u, record.ref(), now)
		}
		return nil
	})
	return record, err
}

func deleteInternal(store *state.Service, name string, w InternalWrite) (uint64, error) {
	ctx := context.Background()
	now := time.Now()
	var id uint64
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
			if err := q.Apply(ctx, u, pq.DeleteMutation(values.WriteMeta(u.Seq, now.UnixMilli(), 0, apigen.AuthzVerb_AUTHZ_VERB_DELETE), apigen.CoreEntityType_CORE_ENTITY_SECRET, id)); err != nil {
				return err
			}
		}
		if w.Apply != nil {
			return w.Apply(ctx, q, u, ref, now)
		}
		return nil
	})
	return id, err
}

// renameLegacyInternal moves the internal secrets of a store written before
// the reserved prefix was internal. to that prefix. A rename keeps the secret
// id, so no value is sealed again and the store may be locked.
func renameLegacyInternal(store *state.Service) error {
	for _, secret := range List(store.Queries()) {
		if secret.SpaceID() != systemSpaceID {
			continue
		}
		name := secret.Value.Fs.Key
		switch {
		case name == legacyAcmeAccountKey:
			if err := renameSecret(store, secret.SecretID, LegacyAcmeAccount, false); err != nil {
				return err
			}
		case strings.HasPrefix(name, legacyInternalPrefix):
			if err := renameSecret(store, secret.SecretID, InternalPrefix+strings.TrimPrefix(name, legacyInternalPrefix), false); err != nil {
				return err
			}
		}
	}
	return nil
}

// renameSecret renames a secret. byUser refuses a new name that is reserved
// in the secret's space.
func renameSecret(store *state.Service, secretID uint64, newName string, byUser bool) error {
	if !values.ValidName(newName) {
		return values.ErrNameInvalid
	}
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		cur, err := currentSecret(ctx, q, secretID)
		if err != nil {
			return err
		}
		if cur.Secret.Key == newName {
			return nil
		}
		if byUser && IsInternal(cur.Secret.SpaceID, newName) {
			return ErrReservedName
		}
		if taken, err := values.NameTaken(ctx, q, cur.Secret.SpaceID, cur.Secret.DirectoryID, newName, apigen.CoreEntityType_CORE_ENTITY_SECRET, cur.Secret.ID); err != nil {
			return err
		} else if taken {
			return values.ErrAlreadyExists
		}
		entity := cur.entity()
		entity.Fs.Key = newName
		return q.Apply(ctx, u, secretMutation(u.Seq, time.Now().UnixMilli(), 0, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, cur.Secret.ID, entity))
	})
}

func MoveDirectory(store *state.Service, secretID, newDirectoryID uint64) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return q.Apply(ctx, u, secretMutation(u.Seq, time.Now().UnixMilli(), 0, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, cur.Secret.ID, entity))
	})
}

func moveSecret(store *state.Service, move values.ValueMove, directoryID uint64, unlocked bool, reseal func(cur current, cloneID uint64) (SealedValue, error), committed *Record) (*values.MovePlan, error) {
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
		src.Clone = func(cloneID uint64, meta pq.EventMeta) (pq.Mutation, error) {
			sealed, err := reseal(cur, cloneID)
			if err != nil {
				return pq.Mutation{}, err
			}
			*committed = Record{
				SecretID: cloneID, Key: cur.Secret.Key, Version: 1, SpaceID: move.DestSpace,
				SMKVersion: sealed.SMKVersion, Ciphertext: sealed.Ciphertext, Nonce: sealed.Nonce, CreatedAt: meta.EventTime, Author: meta.Author,
			}
			entity := sealedEntity(apigen.Secret{Fs: apigen.SecretFs{Key: cur.Secret.Key, DirectoryID: values.DirectoryRef(directoryID)}, SpaceID: move.DestSpace}, sealed)
			return pq.SecretMutation(meta, cloneID, entity), nil
		}
		return src, nil
	})
}

func deleteSecret(store *state.Service, secretID uint64, inlockValidate func(*pq.Queries) error) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		if inlockValidate != nil {
			if err := inlockValidate(q); err != nil {
				return err
			}
		}
		return DeleteInCommit(ctx, q, u, time.Now(), secretID)
	})
}

// DeleteInCommit deletes a secret inside a commit of the caller. The manager
// that caches the secret is told with Forget once the commit has returned.
func DeleteInCommit(ctx context.Context, q *pq.Queries, u *state.WriteUpdate, now time.Time, secretID uint64) error {
	cur, err := currentSecret(ctx, q, secretID)
	if err != nil {
		return err
	}
	return q.Apply(ctx, u, pq.DeleteMutation(values.WriteMeta(u.Seq, now.UnixMilli(), 0, apigen.AuthzVerb_AUTHZ_VERB_DELETE), apigen.CoreEntityType_CORE_ENTITY_SECRET, cur.Secret.ID))
}
