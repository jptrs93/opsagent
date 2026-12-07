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
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func (k Keyslot) entity() apigen.SecretKeyslot {
	return apigen.SecretKeyslot{
		ID: k.ID, SmkVersion: k.SMKVersion, WrappedSmk: k.WrappedSMK, Nonce: k.Nonce,
		Wrapping: apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{MachineKey: &apigen.MachineKey{NodeID: k.NodeID}}},
	}
}

func listKeyslots(q *pq.Queries) []Keyslot {
	rows := erru.Must(q.ListSecretKeyslots(context.Background()))
	out := make([]Keyslot, 0, len(rows))
	for _, k := range rows {
		if mk := k.Wrapping.Value.MachineKey; mk != nil {
			out = append(out, Keyslot{ID: k.ID, NodeID: mk.NodeID, SMKVersion: k.SmkVersion, WrappedSMK: k.WrappedSmk, Nonce: k.Nonce})
		}
	}
	return out
}

func writeKeyslot(store *state.Engine, k Keyslot, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		kind := pq.Create
		if existing, ok := findSlot(listKeyslots(q), k.NodeID); ok {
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

func initialized(q *pq.Queries) bool {
	ctx := context.Background()
	return len(erru.Must(q.ListSecretKeyslots(ctx))) != 0 || len(erru.Must(q.ListRootKeys(ctx))) != 0
}

func unrevokedRootKeys(q *pq.Queries) []pq.RootKeyRow {
	var out []pq.RootKeyRow
	for _, k := range erru.Must(q.ListRootKeys(context.Background())) {
		if !k.Key.RevokedAt.Present {
			out = append(out, k)
		}
	}
	return out
}

func replaceRootKeys(store *state.Engine, key apigen.RootKey, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY)
		if err != nil {
			return err
		}
		ms := []pq.Mutation{pq.RootKeyMutation(pq.Create, id, key)}
		for _, k := range unrevokedRootKeys(q) {
			k.Key.RevokedAt = apigen.Some(b.Now())
			ms = append(ms, pq.RootKeyMutation(pq.Update, k.Key.ID, k.Key))
		}
		b.Apply(ctx, ms...)
		return nil
	})
}

func promoteFormerRootKey(store *state.Engine) error {
	ctx := context.Background()
	former := func(q *pq.Queries) []apigen.SecretKeyslot {
		var out []apigen.SecretKeyslot
		for _, k := range erru.Must(q.ListSecretKeyslots(ctx)) {
			if k.Wrapping.Value.FormerRootKey != nil {
				out = append(out, k)
			}
		}
		return out
	}
	if len(former(store.Queries())) == 0 {
		return nil
	}
	return state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		var ms []pq.Mutation
		for _, k := range former(q) {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY)
			if err != nil {
				return err
			}
			ms = append(ms,
				pq.RootKeyMutation(pq.Create, id, apigen.RootKey{SmkVersion: k.SmkVersion, WrappedSmk: k.WrappedSmk, Nonce: k.Nonce, KdfSalt: k.Wrapping.Value.FormerRootKey.KdfSalt}),
				pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, k.ID))
		}
		if len(ms) != 0 {
			b.Apply(ctx, ms...)
		}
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
		return current{}, laws.ErrValueNotFound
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
	if !laws.ValidValueName(name) {
		return Record{}, laws.ErrValueNameInvalid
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
			return laws.ErrValueAlreadyExists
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
