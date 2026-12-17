// Package founding derives the key material a cluster is founded on in the
// storage format after the migration. docs/engineering/go-migration-preparation.md
// states each derivation and the Rust code it matches.
package founding

import (
	"crypto/ecdh"
	"crypto/ed25519"
	"crypto/hkdf"
	"crypto/hpke"
	"crypto/rand"
	"crypto/sha256"
	"encoding/binary"
	"strings"

	"golang.org/x/crypto/argon2"
	"golang.org/x/crypto/chacha20poly1305"
)

const (
	KeyLen            = 32
	SaltLen           = 16
	RootID     uint64 = 1
	KeyVersion        = 1

	PurposePrimaryMaster uint32 = 1
	PurposeKeeper        uint32 = 2

	vaultSalt    = "OpenDeploy/vault/v1"
	recoveryInfo = "OpenDeploy/custodial-recovery/v1"
)

func derive(secret []byte, info string) []byte {
	key, err := hkdf.Key(sha256.New, secret, []byte(vaultSalt), info, KeyLen)
	if err != nil {
		panic(err)
	}
	return key
}

func signingKey(secret []byte, domain string) ed25519.PrivateKey {
	return ed25519.NewKeyFromSeed(derive(secret, domain))
}

func public(key ed25519.PrivateKey) []byte {
	return []byte(key.Public().(ed25519.PublicKey))
}

func normalizeCode(code string) string {
	code = strings.ToUpper(strings.TrimSpace(code))
	code = strings.ReplaceAll(code, "-", "")
	return strings.ReplaceAll(code, " ", "")
}

func groupCode(normalized string) string {
	var b strings.Builder
	for i := 0; i < len(normalized); i++ {
		if i > 0 && i%5 == 0 {
			b.WriteByte('-')
		}
		b.WriteByte(normalized[i])
	}
	return b.String()
}

func RootSecret(code string, salt []byte) []byte {
	return argon2.IDKey([]byte(normalizeCode(code)), salt, 3, 64*1024, 4, KeyLen)
}

// The founder key is derived from the text of the code, so the code is put
// in the form it is printed in before the derivation.
func FounderPublicKey(code string) []byte {
	return public(signingKey([]byte(groupCode(normalizeCode(code))), "control founder"))
}

func NodeSigningPublicKey(seed []byte) []byte {
	return public(signingKey(seed, "node signature"))
}

type Root struct {
	ID                uint64 `json:"id"`
	KdfSalt           []byte `json:"kdf_salt"`
	RecoveryPublicKey []byte `json:"recovery_public_key"`
	SigningPublicKey  []byte `json:"signing_public_key"`
}

func DeriveRoot(secret, salt []byte) Root {
	recovery, err := hpke.DHKEM(ecdh.X25519()).DeriveKeyPair(derive(secret, recoveryInfo))
	if err != nil {
		panic(err)
	}
	return Root{
		ID:                RootID,
		KdfSalt:           salt,
		RecoveryPublicKey: recovery.PublicKey().Bytes(),
		SigningPublicKey:  public(signingKey(secret, "administrative signature")),
	}
}

func varint(out []byte, tag, v uint64) []byte {
	return binary.AppendUvarint(binary.AppendUvarint(out, tag<<3), v)
}

func blob(out []byte, tag uint64, b []byte) []byte {
	out = binary.AppendUvarint(binary.AppendUvarint(out, tag<<3|2), uint64(len(b)))
	return append(out, b...)
}

const (
	schemeHpkeX25519     = 2
	smkRecoverySymmetric = 1
	writeTrustTrusted    = 1
)

func (r Root) Encode() []byte {
	out := varint(nil, 1, r.ID)
	out = blob(out, 2, r.KdfSalt)
	out = blob(out, 3, blob(varint(nil, 1, schemeHpkeX25519), 2, r.RecoveryPublicKey))
	out = varint(out, 4, smkRecoverySymmetric)
	return blob(out, 6, r.SigningPublicKey)
}

func (r Root) Commitment() []byte {
	sum := sha256.Sum256(append([]byte("OpenDeploy/initial-root/v1"), r.Encode()...))
	return sum[:]
}

type Master struct {
	Key, Keeper, Machine, Identity []byte
}

func GenerateMaster() Master {
	raw := make([]byte, 4*KeyLen)
	rand.Read(raw)
	return MasterFromBytes(raw)
}

func MasterFromBytes(raw []byte) Master {
	return Master{Key: raw[:32], Keeper: raw[32:64], Machine: raw[64:96], Identity: raw[96:128]}
}

func (m Master) Bytes() []byte {
	out := make([]byte, 0, 4*KeyLen)
	out = append(out, m.Key...)
	out = append(out, m.Keeper...)
	out = append(out, m.Machine...)
	return append(out, m.Identity...)
}

func (m Master) SigningPublicKey() []byte { return NodeSigningPublicKey(m.Identity) }

type Statement struct {
	Nonce                []byte
	RootCommitment       []byte
	LeaderNodeID         uint64
	LeaderSigningKey     []byte
	RootSigningPublicKey []byte
}

func (s Statement) Encode() []byte {
	out := varint(nil, 1, 1)
	out = blob(out, 2, blob(nil, 1, blob(blob(nil, 1, s.Nonce), 2, s.RootCommitment)))
	out = blob(out, 3, blob(varint(nil, 1, s.LeaderNodeID), 2, s.LeaderSigningKey))
	return blob(out, 5, varint(blob(nil, 1, s.RootSigningPublicKey), 4, writeTrustTrusted))
}

func (s Statement) TenantID() []byte {
	sum := sha256.Sum256(append([]byte("OpenDeploy/control/v1"), s.Encode()...))
	return sum[:]
}

type Slot struct {
	Purpose    uint32 `json:"purpose"`
	KeyVersion uint32 `json:"key_version"`
	Nonce      []byte `json:"nonce"`
	Ciphertext []byte `json:"ciphertext"`
}

func slotContext(tenant []byte, root bool, id uint64, purpose, version uint32) []byte {
	out := append([]byte("OpenDeploy/slot/v1"), tenant...)
	if root {
		out = append(out, 1)
	} else {
		out = append(out, 0)
	}
	out = binary.BigEndian.AppendUint64(out, id)
	out = binary.BigEndian.AppendUint32(out, purpose)
	return binary.BigEndian.AppendUint32(out, version)
}

func slotPayload(m Master, purpose uint32) []byte {
	if purpose == PurposePrimaryMaster {
		return append(append([]byte(nil), m.Key...), m.Identity...)
	}
	return m.Keeper
}

func sealSlot(tenant []byte, root bool, id uint64, secret []byte, m Master, purpose uint32, nonce []byte) Slot {
	aad := slotContext(tenant, root, id, purpose, KeyVersion)
	aead, err := chacha20poly1305.NewX(derive(secret, string(aad)))
	if err != nil {
		panic(err)
	}
	return Slot{Purpose: purpose, KeyVersion: KeyVersion, Nonce: nonce, Ciphertext: aead.Seal(nil, nonce, slotPayload(m, purpose), aad)}
}

func RecoverySlots(tenant, rootSecret []byte, m Master) []Slot {
	var out []Slot
	for _, purpose := range []uint32{PurposePrimaryMaster, PurposeKeeper} {
		nonce := make([]byte, chacha20poly1305.NonceSizeX)
		rand.Read(nonce)
		out = append(out, sealSlot(tenant, true, RootID, rootSecret, m, purpose, nonce))
	}
	return out
}

func OpenRecoverySlots(tenant, rootSecret []byte, slots []Slot) (key, keeper, identity []byte, err error) {
	for _, s := range slots {
		aad := slotContext(tenant, true, RootID, s.Purpose, s.KeyVersion)
		aead, aeadErr := chacha20poly1305.NewX(derive(rootSecret, string(aad)))
		if aeadErr != nil {
			panic(aeadErr)
		}
		plain, openErr := aead.Open(nil, s.Nonce, s.Ciphertext, aad)
		if openErr != nil {
			return nil, nil, nil, openErr
		}
		if s.Purpose == PurposePrimaryMaster {
			key, identity = plain[:KeyLen], plain[KeyLen:]
		} else {
			keeper = plain
		}
	}
	return key, keeper, identity, nil
}
