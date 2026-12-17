package migrate

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/hex"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/lib/custody"
	"github.com/jptrs93/opsagent/backend/lib/founding"
)

const (
	leaderAssignment = 1
	acmeCertificate  = "internal.acme.cert."
)

// A converted event was not authored as a request of the Rust primary, so
// its wraps name no write. The Rust primary compares the origin of a wrap
// with a write it accepts and never with a block it replays.
var origin = make([]byte, custody.OriginLen)

// vault is the key state of a conversion with keys. Space 0 is never
// converted, so it indexes the system key.
type vault struct {
	keys   map[uint64]custody.Key
	held   map[uint64][]byte
	staged map[uint64][]dm.Event
}

// A dry run builds the events of a key with no material and keeps their
// count alone, so array copies where a conversion would refuse a short slice.
func array(b []byte) (out [32]byte) {
	copy(out[:], b)
	return out
}

func keyslot(id uint64, s founding.Slot, recipient dm.SecretKeyslotRecipient) dm.Mutation {
	return create(&dm.SecretKeyslot{ID: id, Purpose: dm.KeyPurpose(s.Purpose), KeyVersion: s.KeyVersion, Recipient: recipient})
}

func (c *converter) system(operation uint32, at int64, mutations ...dm.Mutation) dm.Event {
	return dm.Event{
		Header:    dm.EventHeader{AuthorKind: dm.AuthorKindNode, Author: c.primary, AuthorTime: at, OperationID: operation},
		Mutations: mutations,
	}
}

// foundCustody writes the block that founds the keys and returns the
// establishment of the system key. The Rust engine authenticates a
// contribution against the assignment and the node of the state before its
// block, so no key is established in the block that creates them.
func (c *converter) foundCustody(ctx context.Context, control dm.Event, at int64) ([]dm.Event, error) {
	k, f := c.keys, c.founding
	root := k.Root
	if len(root.SigningPublicKey) != 32 || len(k.RecoverySlots) != 2 || !bytes.Equal(root.Commitment(), f.RootCommitment) || !bytes.Equal(k.Master.SigningPublicKey(), f.NodeSigningPublicKeys[c.primary]) {
		return nil, errors.New("the keys do not belong to the founding statement")
	}
	c.vault.keys = map[uint64]custody.Key{}
	machine := make([]founding.Slot, 2)
	if !c.dry {
		machine = custody.MachineSlots(c.tenant[:], c.primary, k.Master)
	}
	access := dm.Event{
		Header: dm.EventHeader{AuthorKind: dm.AuthorKindRootKey, OperationID: dm.SystemBootstrapAccess, AuthorTime: at},
		Mutations: []dm.Mutation{create(&dm.RootKey{
			ID:                root.ID,
			KdfSalt:           root.KdfSalt,
			RecoveryPublicKey: dm.WrapKey{Scheme: dm.RecoverySchemeHpkeX25519, PublicKey: root.RecoveryPublicKey},
			SmkRecovery:       dm.SmkRecoverySymmetric,
			SigningPublicKey:  [32]byte(root.SigningPublicKey),
		})},
	}
	slots := c.system(dm.SystemPrepareCustody, at)
	for i := range 2 {
		r, m := k.RecoverySlots[i], machine[i]
		access.Mutations = append(access.Mutations, keyslot(uint64(1+i), r, dm.SecretKeyslotRecipient{Recovery: &dm.Recovery{
			RootKeyID: root.ID,
			Wrap:      dm.RecoveryWrap{SymmetricWrap: &dm.SymmetricWrap{Nonce: r.Nonce, Ciphertext: r.Ciphertext}},
		}}))
		slots.Mutations = append(slots.Mutations, keyslot(uint64(3+i), m, dm.SecretKeyslotRecipient{Machine: &dm.Machine{
			NodeID: c.primary,
			Wrap:   dm.SymmetricWrap{Nonce: m.Nonce, Ciphertext: m.Ciphertext},
		}}))
	}
	pending, acquire, err := c.mint(at, 0)
	if err != nil {
		return nil, err
	}
	leader := c.primary
	pending.Mutations = append([]dm.Mutation{create(&dm.CustodyAssignment{
		ID:     leaderAssignment,
		Holder: dm.CustodyAssignmentHolder{NodeId: &leader},
		Spaces: dm.CustodyAssignmentSpaces{AllSpaces: &dm.AllSpaces{}},
		System: true,
	})}, pending.Mutations...)
	block := dm.Block{Seq: 1, Epoch: 1, Time: at, Core: []dm.Event{control, access, pending, slots}}
	return acquire, c.write(ctx, block, nil)
}

// mint makes the key of a space and the events that hold it. The share is
// on disk before the transaction that holds the key commits. A dry run
// takes the key the new log established and mints nothing.
func (c *converter) mint(at int64, space uint64) (pending dm.Event, acquire []dm.Event, err error) {
	v := &c.vault
	key := custody.Key{Cluster: c.tenant[:], ID: uint64(len(v.keys) + 1), SpaceID: nonzero(space), Epoch: 1}
	var m custody.Minted
	var signature []byte
	if c.dry {
		key.PublicKey = v.held[key.ID]
	} else {
		var share []byte
		share, m = custody.Mint(c.keys.Master, c.keys.Root, key, c.primary, c.genesis.Statement.Sequence, leaderAssignment)
		if err = custody.WriteLocal(c.keys.Dir, c.keys.Master, [][]byte{share}); err != nil {
			return
		}
		key = m.Key
		signature = custody.SignContribution(c.keys.Master, m.Contribution, c.primary, at)
	}
	v.keys[space] = key
	t, p := m.Contribution.Terms, m.Contribution.Proof
	record := func(state dm.CustodialKeyState) *dm.CustodialKey {
		return &dm.CustodialKey{ID: key.ID, SpaceID: key.SpaceID, Epoch: key.Epoch, State: state}
	}
	established := create(record(dm.CustodialKeyState{Established: &dm.Established{PublicKey: array(key.PublicKey)}}))
	established.Header.Version, established.Header.Kind = 2, dm.MutationKindUpdate
	contribution := c.system(dm.ClusterAcquireCustody, at, create(&dm.CustodianContribution{
		ID: key.ID,
		Offer: dm.MintOffer{Signature: &m.Contribution.OfferSignature, Terms: dm.MintTerms{
			Cluster:         c.tenant,
			Leader:          t.Leader,
			LeadershipEpoch: t.LeadershipEpoch,
			AssignmentID:    t.AssignmentID,
			Suite:           dm.CustodySuiteStandard,
			KeyID:           t.KeyID,
			SpaceID:         t.SpaceID,
			KeyEpoch:        t.KeyEpoch,
			RootID:          t.RootID,
			RecoveryKeyHash: array(t.RecoveryKeyHash),
			Attempt:         array(t.Attempt),
		}},
		CustodianPoint: array(m.Contribution.CustodianPoint),
		Proof:          dm.ShareProof{Challenge: array(p.Challenge), Response: array(p.Response)},
		RecoveryHash:   array(m.Contribution.RecoveryHash),
	}))
	contribution.Signature = signature
	recovery := create(&dm.CustodialKeyRecovery{ID: key.ID, KeyID: key.ID, RootKeyID: c.keys.Root.ID, Material: dm.CustodialKeyRecoveryMaterial{Standard: &dm.Standard{
		WrappedPrivateKey: dm.AsymmetricWrap{Encapsulation: m.Recovery.Encapsulation, Nonce: m.Recovery.Nonce, Ciphertext: m.Recovery.Ciphertext},
	}}})
	pending = c.system(dm.SystemPrepareCustody, at, create(record(dm.CustodialKeyState{Pending: &dm.Pending{}})))
	return pending, []dm.Event{contribution, c.system(dm.SystemAcquireCustody, at, established, recovery)}, nil
}

// stage mints the key of each space the block creates before the block is
// converted: a secret finds the key of its space wherever the block places
// the two.
func (c *converter) stage(b *old.Block) error {
	c.vault.staged = map[uint64][]dm.Event{}
	for _, e := range b.Core.Value.Events {
		for i := range e.Mutations {
			m := &e.Mutations[i]
			t, id := m.Type(), m.EntityID()
			if t != old.CoreEntityType_CORE_ENTITY_SPACE || id == 0 || m.Header.Version != 1 || c.history.dropped[source{t, id}] {
				continue
			}
			pending, acquire, err := c.mint(b.Time, id)
			if err != nil {
				return err
			}
			c.vault.staged[id] = append([]dm.Event{pending}, acquire...)
		}
	}
	return nil
}

// keyEvents are the events that follow the event that creates a space.
func (c *converter) keyEvents(m dm.MutationHeader) []dm.Event {
	if dm.EntityType(m.EntityType) != dm.TypeSpace || m.Version != 1 {
		return nil
	}
	return c.vault.staged[m.EntityID]
}

func (c *converter) reseal(x *old.Secret) (*dm.SecretSealed, error) {
	custodial := x.SpaceID != 0 || strings.HasPrefix(x.Fs.Key, acmeCertificate)
	key, held := c.vault.keys[x.SpaceID]
	if custodial && !held {
		return nil, fmt.Errorf("secret %q names space %d, which has no key", x.Fs.Key, x.SpaceID)
	}
	if c.dry {
		return nil, nil
	}
	value, err := c.keys.Open(x)
	if err != nil {
		return nil, fmt.Errorf("opening secret %q: %w", x.Fs.Key, err)
	}
	if !custodial {
		s := custody.SealSystem(c.keys.Master, x.ID, value)
		return &dm.SecretSealed{PrimarySealed: &dm.PrimarySealed{MasterKeyVersion: s.MasterKeyVersion, Ciphertext: s.Ciphertext, Nonce: s.Nonce}}, nil
	}
	s, err := custody.SealSecret(c.keys.Master, key, x.ID, origin, value)
	if err != nil {
		return nil, fmt.Errorf("sealing secret %q of space %d: %w", x.Fs.Key, x.SpaceID, err)
	}
	w := s.SealedDekWrap
	return &dm.SecretSealed{CustodialSealed: &dm.CustodialSealed{
		KeyID:          s.KeyID,
		EncryptedValue: s.EncryptedValue,
		WrapHash:       [32]byte(s.WrapHash),
		SealedDekWrap:  dm.KeeperSeal{KeeperKeyVersion: w.KeeperKeyVersion, Ciphertext: w.Ciphertext, Nonce: w.Nonce},
	}}, nil
}

// hold reads the keys the new log established and opens the share file of
// each, as the Rust primary does at its start.
func (c *converter) hold(ctx context.Context, db *sql.DB) error {
	if c.keys == nil {
		return nil
	}
	rows, err := db.QueryContext(ctx, "SELECT payload FROM mutations WHERE entity_type=? AND version=2", dm.TypeCustodialKey)
	if err != nil {
		return err
	}
	defer rows.Close()
	c.vault.held = map[uint64][]byte{}
	for rows.Next() {
		var payload []byte
		if err := rows.Scan(&payload); err != nil {
			return err
		}
		e, err := dm.Decode(dm.TypeCustodialKey, payload)
		if err != nil {
			return err
		}
		k := e.(*dm.CustodialKey)
		public := k.State.Established.PublicKey[:]
		name := hex.EncodeToString(public)
		content, err := os.ReadFile(filepath.Join(c.keys.Dir, custody.ShareDir, name))
		if err == nil {
			_, err = custody.OpenShareFile(c.keys.Master, name, content)
		}
		if err != nil {
			return fmt.Errorf("share of key %d: %w", k.ID, err)
		}
		c.vault.held[k.ID] = public
	}
	return rows.Err()
}

// VerifySecrets opens every secret version the new log holds with the keys
// of the session and compares it with the same version of the source. It
// writes nothing and counts the versions by seal.
func (s *Session) VerifySecrets(ctx context.Context) (map[string]int, error) {
	k := s.keys
	if k == nil {
		return nil, errors.New("the session holds no keys")
	}
	type version struct {
		id      uint64
		version uint32
	}
	sealed := map[version]*dm.SecretSealed{}
	rows, err := s.db.QueryContext(ctx, "SELECT entity_id, version, payload FROM mutations WHERE entity_type=? AND payload IS NOT NULL", dm.TypeSecret)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	for rows.Next() {
		var at version
		var payload []byte
		if err := rows.Scan(&at.id, &at.version, &payload); err != nil {
			return nil, err
		}
		e, err := dm.Decode(dm.TypeSecret, payload)
		if err != nil {
			return nil, fmt.Errorf("secret %d version %d: %w", at.id, at.version, err)
		}
		sealed[at] = e.(*dm.Secret).Sealed
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	keys := map[uint64]custody.Key{}
	for _, key := range s.c.vault.keys {
		keys[key.ID] = key
	}
	shares := map[uint64][]byte{}
	reveal := func(id uint64, v *dm.SecretSealed) ([]byte, error) {
		if p := v.PrimarySealed; p != nil {
			return custody.OpenSystem(k.Master, id, custody.PrimarySealed{MasterKeyVersion: p.MasterKeyVersion, Ciphertext: p.Ciphertext, Nonce: p.Nonce})
		}
		c := v.CustodialSealed
		key, held := keys[c.KeyID]
		if !held {
			return nil, fmt.Errorf("the session holds no key %d", c.KeyID)
		}
		if shares[key.ID] == nil {
			name := hex.EncodeToString(key.PublicKey)
			content, err := os.ReadFile(filepath.Join(k.Dir, custody.ShareDir, name))
			if err != nil {
				return nil, err
			}
			if shares[key.ID], err = custody.OpenShareFile(k.Master, name, content); err != nil {
				return nil, err
			}
		}
		w := c.SealedDekWrap
		return custody.OpenSecret(k.Master, shares[key.ID], key, id, custody.CustodialSealed{
			KeyID:          c.KeyID,
			EncryptedValue: c.EncryptedValue,
			WrapHash:       c.WrapHash[:],
			SealedDekWrap:  custody.KeeperSeal{KeeperKeyVersion: w.KeeperKeyVersion, Ciphertext: w.Ciphertext, Nonce: w.Nonce},
		})
	}
	counts := map[string]int{"custodial": 0, "system": 0}
	err = s.c.scan(ctx, s.q, 0, s.through, func(b *old.Block) error {
		for _, e := range b.Core.Value.Events {
			for i := range e.Mutations {
				m := &e.Mutations[i]
				at := version{m.EntityID(), m.Header.Version}
				v := sealed[at]
				if m.Type() != old.CoreEntityType_CORE_ENTITY_SECRET || v == nil {
					continue
				}
				delete(sealed, at)
				want, err := k.Open(m.Entity().Value.Secret)
				if err != nil {
					return fmt.Errorf("secret %d version %d of the source: %w", at.id, at.version, err)
				}
				got, err := reveal(at.id, v)
				if err != nil {
					return fmt.Errorf("secret %d version %d: %w", at.id, at.version, err)
				}
				if !bytes.Equal(got, want) {
					return fmt.Errorf("secret %d version %d opens to another value than the source", at.id, at.version)
				}
				if v.PrimarySealed != nil {
					counts["system"]++
				} else {
					counts["custodial"]++
				}
			}
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	for at := range sealed {
		return nil, fmt.Errorf("secret %d version %d is not in the source", at.id, at.version)
	}
	return counts, nil
}
