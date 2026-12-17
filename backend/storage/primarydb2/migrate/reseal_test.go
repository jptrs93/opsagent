package migrate

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/lib/custody"
	"github.com/jptrs93/opsagent/backend/lib/founding"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	log "github.com/jptrs93/opsagent/backend/storage/primarydb2"
)

const testRootCode = "AAAAA-BBBBB-CCCCC-DDDDD-EEEEE-FFFFF-GGGGG-HHHHH-IIIII-JJJJJ-KK"

// sealing holds the keys of a test conversion and what its Open returned.
type sealing struct {
	founding   Founding
	keys       *Keys
	rootSecret []byte
	opened     map[uint64][][]byte
}

// The source of a test seals nothing: the ciphertext of a secret is its value.
func testSealing(t *testing.T) *sealing {
	t.Helper()
	salt := bytes.Repeat([]byte{7}, founding.SaltLen)
	secret := founding.RootSecret(testRootCode, salt)
	root := founding.DeriveRoot(secret, salt)
	raw := make([]byte, 4*founding.KeyLen)
	for i := range raw {
		raw[i] = byte(i + 1)
	}
	master := founding.MasterFromBytes(raw)
	f := Founding{
		Nonce:                 bytes.Repeat([]byte{9}, 32),
		RootCommitment:        root.Commitment(),
		RootSigningPublicKey:  founding.FounderPublicKey(testRootCode),
		NodeSigningPublicKeys: map[uint64][]byte{1: master.SigningPublicKey(), 2: bytes.Repeat([]byte{3}, 32)},
	}
	tenant := founding.Statement{Nonce: f.Nonce, RootCommitment: f.RootCommitment, LeaderNodeID: 1, LeaderSigningKey: master.SigningPublicKey(), RootSigningPublicKey: f.RootSigningPublicKey}.TenantID()
	s := &sealing{founding: f, rootSecret: secret, opened: map[uint64][][]byte{}}
	s.keys = &Keys{
		Master:        master,
		Root:          root,
		RecoverySlots: founding.RecoverySlots(tenant, secret, master),
		Dir:           t.TempDir(),
		Open: func(x *old.Secret) ([]byte, error) {
			value := x.Sealed.Value.Ciphertext
			s.opened[x.ID] = append(s.opened[x.ID], value)
			return value, nil
		},
	}
	return s
}

func secret(kind old.MutationKind, id, space uint64, key, value string) pq.Mutation {
	return pq.SecretMutation(kind, id, old.Secret{
		Fs:      old.SecretFs{Key: key},
		SpaceID: space,
		Sealed:  old.Some(old.SealedSecret{SmkVersion: 1, Ciphertext: []byte(value), Nonce: []byte("nonce")}),
	})
}

func shares(t *testing.T, dir string) []string {
	t.Helper()
	entries, err := os.ReadDir(filepath.Join(dir, custody.ShareDir))
	if err != nil {
		t.Fatal(err)
	}
	var names []string
	for _, e := range entries {
		names = append(names, e.Name())
	}
	return names
}

// opens replays the new log and opens every secret version with the share
// files of the data directory. It returns the values by secret. A secret
// can precede the establishment of its key in the log, so the keys are read
// first.
func (s *sealing) opens(t *testing.T, db *sql.DB, tenant [32]byte) map[uint64][][]byte {
	t.Helper()
	m := s.keys.Master
	keys := map[uint64]custody.Key{}
	held := map[uint64][]byte{}
	out := map[uint64][][]byte{}
	each := func(visit func(dm.Mutation) error) {
		t.Helper()
		err := log.Replay(t.Context(), db, func(b dm.Block) error {
			for _, e := range b.Core {
				for _, change := range e.Mutations {
					if err := visit(change); err != nil {
						return err
					}
				}
			}
			return nil
		})
		if err != nil {
			t.Fatal(err)
		}
	}
	each(func(change dm.Mutation) error {
		switch v := change.Value.(type) {
		case *dm.CustodialKey:
			if v.State.Established == nil {
				return nil
			}
			public := v.State.Established.PublicKey[:]
			name := hex.EncodeToString(public)
			content, err := os.ReadFile(filepath.Join(s.keys.Dir, custody.ShareDir, name))
			if err != nil {
				return err
			}
			if held[v.ID], err = custody.OpenShareFile(m, name, content); err != nil {
				return err
			}
			keys[v.ID] = custody.Key{Cluster: tenant[:], ID: v.ID, SpaceID: v.SpaceID, Epoch: v.Epoch, PublicKey: public}
		case *dm.CustodialKeyRecovery:
			w := v.Material.Standard.WrappedPrivateKey
			share, err := custody.OpenRecoveryCopy(s.rootSecret, s.keys.Root, keys[v.KeyID], custody.AsymmetricWrap{Encapsulation: w.Encapsulation, Nonce: w.Nonce, Ciphertext: w.Ciphertext})
			if err != nil || !bytes.Equal(share, held[v.KeyID]) {
				t.Fatalf("the root does not recover key %d: %v", v.KeyID, err)
			}
		}
		return nil
	})
	each(func(change dm.Mutation) error {
		v, ok := change.Value.(*dm.Secret)
		if !ok {
			return nil
		}
		var value []byte
		var err error
		if p := v.Sealed.PrimarySealed; p != nil {
			if v.SpaceID != nil || strings.HasPrefix(v.Key, acmeCertificate) {
				t.Fatalf("secret %d %q is sealed under the master key", v.ID, v.Key)
			}
			value, err = custody.OpenSystem(m, v.ID, custody.PrimarySealed{MasterKeyVersion: p.MasterKeyVersion, Ciphertext: p.Ciphertext, Nonce: p.Nonce})
		} else {
			c := v.Sealed.CustodialSealed
			key := keys[c.KeyID]
			if !reflect.DeepEqual(key.SpaceID, v.SpaceID) {
				t.Fatalf("secret %d is sealed under the key of another space", v.ID)
			}
			w := c.SealedDekWrap
			value, err = custody.OpenSecret(m, held[c.KeyID], key, v.ID, custody.CustodialSealed{
				KeyID:          c.KeyID,
				EncryptedValue: c.EncryptedValue,
				WrapHash:       c.WrapHash[:],
				SealedDekWrap:  custody.KeeperSeal{KeeperKeyVersion: w.KeeperKeyVersion, Ciphertext: w.Ciphertext, Nonce: w.Nonce},
			})
		}
		if err != nil {
			t.Fatalf("secret %d version %d: %v", v.ID, change.Header.Version, err)
		}
		out[v.ID] = append(out[v.ID], value)
		return nil
	})
	return out
}

func operationsOf(events []dm.Event) []uint32 {
	var out []uint32
	for _, e := range events {
		out = append(out, e.Header.OperationID)
	}
	return out
}

func TestAConversionWithKeysSealsAsTheRustPrimary(t *testing.T) {
	ctx := t.Context()
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	none := func(*old.Block) error { return nil }
	// One event states the secrets of a space ahead of the space.
	err := write(t, q, 9000, none,
		secret(pq.Create, 11, 40, "token", "first"),
		secret(pq.Create, 12, 0, "internal.cluster.ca.key", "authority"),
		secret(pq.Create, 13, 0, "internal.acme.cert.example.org", "certificate"),
		space(40, "sealed"),
		secret(pq.Update, 11, 40, "token", "second"))
	if err != nil {
		t.Fatal(err)
	}
	s := testSealing(t)
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	session, err := Open(ctx, q, db, s.founding, s.keys)
	if err != nil {
		t.Fatal(err)
	}
	if err = session.Check(ctx); err != nil {
		t.Fatal(err)
	}
	plain := newLog(t, filepath.Join(t.TempDir(), "plain.db"))
	without, err := Open(ctx, q, plain, s.founding, nil)
	if err != nil {
		t.Fatal(err)
	}
	// The system key, and the keys of spaces 1, 2, 5 and 40: four mutations
	// each beside the root key, the four keyslots and the assignment.
	first, bare := session.Report(), without.Report()
	if first.Blocks != bare.Blocks+1 || first.Mutations != bare.Mutations+5*4+6 || first.TenantID != bare.TenantID {
		t.Fatalf("with keys %+v, without %+v", first, bare)
	}
	machine, err := os.ReadFile(filepath.Join(s.keys.Dir, custody.MasterKeyFile))
	if err != nil || !bytes.Equal(machine, s.keys.Master.Machine) {
		t.Fatal("master.key is not the machine key", err)
	}
	if names := shares(t, s.keys.Dir); len(names) != 5 {
		t.Fatalf("share files %v", names)
	}

	var blocks []dm.Block
	if err = log.Replay(ctx, db, func(b dm.Block) error { blocks = append(blocks, b); return nil }); err != nil {
		t.Fatal(err)
	}
	if got, want := operationsOf(blocks[0].Core), []uint32{dm.SystemApplyControl, dm.SystemBootstrapAccess, dm.SystemPrepareCustody, dm.SystemPrepareCustody}; !reflect.DeepEqual(got, want) {
		t.Fatalf("the founding block holds %x", got)
	}
	if got := operationsOf(blocks[1].Core); got[0] != dm.ClusterAcquireCustody || got[1] != dm.SystemAcquireCustody || len(blocks[1].Core[0].Signature) != 64 {
		t.Fatalf("the system key is established by %x", got)
	}
	last := blocks[len(blocks)-1].Core
	if got, want := operationsOf(last), []uint32{dm.ClientEntityWrites, dm.SystemPrepareCustody, dm.ClusterAcquireCustody, dm.SystemAcquireCustody}; !reflect.DeepEqual(got, want) {
		t.Fatalf("the block of space 40 holds %x", got)
	}
	root := blocks[0].Core[1].Mutations[0].Value.(*dm.RootKey)
	if encoded, err := dm.Encode(root); err != nil || !bytes.Equal(encoded, s.keys.Root.Encode()) {
		t.Fatal("the root key record is not the one the founding statement commits to", err)
	}

	tenant := session.Tenant()
	values := s.opens(t, db, tenant)
	if len(values) != 3 || !reflect.DeepEqual(values, s.opened) {
		t.Fatalf("opened %v, the source held %v", values, s.opened)
	}
	if got := values[11]; string(got[0]) != "first" || string(got[1]) != "second" {
		t.Fatalf("secret 11 holds %q", got)
	}
	if counts, err := session.VerifySecrets(ctx); err != nil || counts["custodial"] != 3 || counts["system"] != 1 {
		t.Fatalf("verified %v, %v", counts, err)
	}
	if _, err := without.VerifySecrets(ctx); err == nil {
		t.Fatal("a session with no keys verified secrets")
	}

	seq, hashes := head(t, db)
	opened := len(s.opened[11])
	reloaded, err := Open(ctx, q, db, s.founding, s.keys)
	if err != nil {
		t.Fatal(err)
	}
	if again, same := head(t, db); again != seq || same != hashes || reloaded.Report() != first {
		t.Fatalf("a reload gave %+v after %+v", reloaded.Report(), first)
	}
	if len(shares(t, s.keys.Dir)) != 5 || len(s.opened[11]) != opened {
		t.Fatal("a reload minted a key or opened a secret")
	}

	// A rolled back block leaves a share no key names; the next block mints its own.
	err = write(t, q, 9100, func(b *old.Block) error {
		p, err := reloaded.Prepare(ctx, b)
		if err != nil {
			return err
		}
		if err = p.Rollback(ctx); err != nil {
			return err
		}
		return os.ErrInvalid
	}, space(41, "never"))
	if err != os.ErrInvalid {
		t.Fatal(err)
	}
	var pending *Pending
	err = write(t, q, 9200, func(b *old.Block) (err error) {
		pending, err = reloaded.Prepare(ctx, b)
		return err
	}, space(41, "later"), secret(pq.Create, 14, 41, "token", "third"))
	if err != nil {
		t.Fatal(err)
	}
	sealed, err := pending.Commit()
	if err != nil {
		t.Fatal(err)
	}
	if got := operationsOf(sealed.Core); len(got) != 4 || len(sealed.Core[2].Signature) != 64 {
		t.Fatalf("the block of space 41 holds %x", got)
	}
	var stored dm.Block
	if err = log.Replay(ctx, db, func(b dm.Block) error { stored = b; return nil }); err != nil {
		t.Fatal(err)
	}
	a, _ := sealed.EncodeUnsigned()
	b, _ := stored.EncodeUnsigned()
	if !bytes.Equal(a, b) {
		t.Fatal("the block the session returned differs from the block the log holds")
	}
	if err = reloaded.Check(ctx); err != nil {
		t.Fatal(err)
	}
	if got := s.opens(t, db, tenant)[14]; len(got) != 1 || string(got[0]) != "third" {
		t.Fatalf("secret 14 holds %q", got)
	}
	if len(shares(t, s.keys.Dir)) != 7 {
		t.Fatalf("share files %v", shares(t, s.keys.Dir))
	}
	if counts, err := reloaded.VerifySecrets(ctx); err != nil || counts["custodial"] != 4 || counts["system"] != 1 {
		t.Fatalf("verified %v, %v", counts, err)
	}

	source := s.keys.Open
	s.keys.Open = func(*old.Secret) ([]byte, error) { return nil, nil }
	err = write(t, q, 9300, func(b *old.Block) error {
		_, err := reloaded.Prepare(ctx, b)
		return err
	}, secret(pq.Create, 15, 41, "blank", "sealed"))
	if !errors.Is(err, custody.ErrEmptyValue) || !strings.Contains(err.Error(), `"blank"`) {
		t.Fatal("a custodial secret with no value was converted", err)
	}
	if again, _ := head(t, db); again != seq+1 || reloaded.Through() != 8 {
		t.Fatalf("head %d, through %d", again, reloaded.Through())
	}
	s.keys.Open = source

	damaged, err := log.Lookup(ctx, db, dm.TypeSecret, 11, 2)
	if err != nil {
		t.Fatal(err)
	}
	damaged.(*dm.Secret).Sealed.CustodialSealed.EncryptedValue[30] ^= 1
	payload, err := dm.Encode(damaged)
	if err != nil {
		t.Fatal(err)
	}
	if _, err = db.Exec("UPDATE mutations SET payload=? WHERE entity_type=? AND entity_id=11 AND version=2", payload, dm.TypeSecret); err != nil {
		t.Fatal(err)
	}
	_, err = reloaded.VerifySecrets(ctx)
	if err == nil || !strings.Contains(err.Error(), "secret 11 version 2") || strings.Contains(err.Error(), "token") || strings.Contains(err.Error(), "second") {
		t.Fatal("a damaged value was verified", err)
	}
}

func TestAReloadKeepsTheFoundingOfTheFirstConversion(t *testing.T) {
	ctx := t.Context()
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	first, err := Open(ctx, q, db, testFounding(), nil)
	if err != nil {
		t.Fatal(err)
	}
	seq, hashes := head(t, db)
	later := testFounding()
	later.Nonce = bytes.Repeat([]byte{8}, 32)
	later.NodeSigningPublicKeys[2] = bytes.Repeat([]byte{4}, 32)
	later.NodeSigningPublicKeys[3] = bytes.Repeat([]byte{5}, 32)
	reloaded, err := Open(ctx, q, db, later, nil)
	if err != nil {
		t.Fatal(err)
	}
	if again, same := head(t, db); again != seq || same != hashes || reloaded.Tenant() != first.Tenant() {
		t.Fatal("a reload founded the history anew")
	}
	stored := func() Founding {
		t.Helper()
		var raw []byte
		var f Founding
		if err := db.QueryRow("SELECT founding FROM conversion").Scan(&raw); err != nil {
			t.Fatal(err)
		}
		if err := json.Unmarshal(raw, &f); err != nil {
			t.Fatal(err)
		}
		return f
	}
	if f := stored(); !reflect.DeepEqual(f, testFounding()) {
		t.Fatalf("the new log stores %+v", f)
	}
	var pending *Pending
	err = write(t, q, 9000, func(b *old.Block) (err error) {
		pending, err = reloaded.Prepare(ctx, b)
		return err
	}, space(40, "later"))
	if err != nil {
		t.Fatal(err)
	}
	if _, err = pending.Commit(); err != nil {
		t.Fatal(err)
	}
	want := testFounding()
	want.NodeSigningPublicKeys[3] = later.NodeSigningPublicKeys[3]
	if f := stored(); !reflect.DeepEqual(f, want) {
		t.Fatalf("the new log stores %+v", f)
	}
}

func TestKeysOfAnotherFoundingAreRefused(t *testing.T) {
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	s := testSealing(t)
	s.founding.RootCommitment = make([]byte, 32)
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	if _, err := Open(context.Background(), q, db, s.founding, s.keys); err == nil {
		t.Fatal("keys of another root were accepted")
	}
	if _, err := os.Stat(filepath.Join(s.keys.Dir, custody.MasterKeyFile)); !os.IsNotExist(err) {
		t.Fatal("a refused conversion wrote the machine key", err)
	}
}
