package custody

import (
	"bytes"
	"crypto/ecdh"
	"crypto/ed25519"
	"crypto/hkdf"
	"crypto/hpke"
	"crypto/rand"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"

	"golang.org/x/crypto/chacha20poly1305"

	"github.com/jptrs93/opsagent/backend/lib/founding"
)

const (
	vaultSalt     = "OpenDeploy/vault/v1"
	recoveryInfo  = "OpenDeploy/custodial-recovery/v1"
	keeperDomain  = "OpenDeploy/keeper/v2"
	slotDomain    = "OpenDeploy/slot/v1"
	nodeSignature = "node signature"

	MasterKeyFile = "master.key"
	ShareDir      = "custody"
)

type KeeperSeal struct {
	KeeperKeyVersion uint32 `json:"keeper_key_version"`
	Ciphertext       []byte `json:"ciphertext"`
	Nonce            []byte `json:"nonce"`
}

type CustodialSealed struct {
	KeyID          uint64     `json:"key_id"`
	EncryptedValue []byte     `json:"encrypted_value"`
	WrapHash       []byte     `json:"wrap_hash"`
	SealedDekWrap  KeeperSeal `json:"sealed_dek_wrap"`
}

type PrimarySealed struct {
	MasterKeyVersion uint32 `json:"master_key_version"`
	Ciphertext       []byte `json:"ciphertext"`
	Nonce            []byte `json:"nonce"`
}

type AsymmetricWrap struct {
	Encapsulation []byte `json:"encapsulation"`
	Nonce         []byte `json:"nonce"`
	Ciphertext    []byte `json:"ciphertext"`
}

func derive(secret []byte, info string) []byte {
	key, err := hkdf.Key(sha256.New, secret, []byte(vaultSalt), info, KeyLen)
	if err != nil {
		panic(err)
	}
	return key
}

func signer(m founding.Master) ed25519.PrivateKey {
	return ed25519.NewKeyFromSeed(derive(m.Identity, nodeSignature))
}

func keeperContext(secretID, keyID uint64, encryptedValue, wrapHash []byte) []byte {
	out := binary.BigEndian.AppendUint64([]byte(keeperDomain), secretID)
	return append(out, ContentHash(keyID, encryptedValue, wrapHash)...)
}

func protect(m founding.Master, secretID uint64, p Parts, nonce []byte) CustodialSealed {
	wrapHash := p.WrapHash()
	aad := keeperContext(secretID, p.Key.ID, p.EncryptedValue, wrapHash)
	return CustodialSealed{
		KeyID:          p.Key.ID,
		EncryptedValue: p.EncryptedValue,
		WrapHash:       wrapHash,
		SealedDekWrap:  KeeperSeal{KeeperKeyVersion: founding.KeyVersion, Ciphertext: seal(m.Keeper, aad, p.Wrap.Encode(), nonce), Nonce: nonce},
	}
}

func Protect(m founding.Master, secretID uint64, p Parts) CustodialSealed {
	return protect(m, secretID, p, random(NonceLen))
}

func Unwrap(m founding.Master, secretID uint64, key Key, s CustodialSealed) (Parts, error) {
	if s.SealedDekWrap.KeeperKeyVersion != founding.KeyVersion || s.KeyID != key.ID {
		return Parts{}, ErrSeal
	}
	aad := keeperContext(secretID, s.KeyID, s.EncryptedValue, s.WrapHash)
	plain, err := open(m.Keeper, aad, s.SealedDekWrap.Nonce, s.SealedDekWrap.Ciphertext)
	if err != nil {
		return Parts{}, err
	}
	wrap, ok := decodeWrap(plain)
	if !ok || !bytes.Equal(sum(plain), s.WrapHash) {
		return Parts{}, ErrSeal
	}
	return Parts{Key: key, EncryptedValue: s.EncryptedValue, Wrap: wrap}, nil
}

func SealSecret(m founding.Master, key Key, secretID uint64, origin, plaintext []byte) (CustodialSealed, error) {
	p, err := Encrypt(key, origin, plaintext)
	if err != nil {
		return CustodialSealed{}, err
	}
	return Protect(m, secretID, p), nil
}

func OpenSecret(m founding.Master, share []byte, key Key, secretID uint64, s CustodialSealed) ([]byte, error) {
	p, err := Unwrap(m, secretID, key, s)
	if err != nil {
		return nil, err
	}
	return p.Open(share)
}

func systemContext(secretID uint64) []byte {
	return fmt.Appendf(nil, "opendeploy-secret:s%d", secretID)
}

func sealSystem(m founding.Master, secretID uint64, plaintext, nonce []byte) PrimarySealed {
	return PrimarySealed{MasterKeyVersion: founding.KeyVersion, Ciphertext: seal(m.Key, systemContext(secretID), plaintext, nonce), Nonce: nonce}
}

func SealSystem(m founding.Master, secretID uint64, plaintext []byte) PrimarySealed {
	return sealSystem(m, secretID, plaintext, random(NonceLen))
}

func OpenSystem(m founding.Master, secretID uint64, s PrimarySealed) ([]byte, error) {
	if s.MasterKeyVersion != founding.KeyVersion {
		return nil, ErrSeal
	}
	return open(m.Key, systemContext(secretID), s.Nonce, s.Ciphertext)
}

func scopeContext(key Key, rootID uint64) []byte {
	out := append([]byte(recoveryInfo), key.Encode()...)
	return append(binary.BigEndian.AppendUint64(out, rootID), "private"...)
}

func labeled(suiteID, label string, data []byte) []byte {
	return append([]byte("HPKE-v1"+suiteID+label), data...)
}

func extract(suiteID string, salt []byte, label string, ikm []byte) []byte {
	prk, err := hkdf.Extract(sha256.New, labeled(suiteID, label, ikm), salt)
	if err != nil {
		panic(err)
	}
	return prk
}

func expand(suiteID string, prk []byte, label string, info []byte, n int) []byte {
	out, err := hkdf.Expand(sha256.New, prk, string(append([]byte{byte(n >> 8), byte(n)}, labeled(suiteID, label, info)...)), n)
	if err != nil {
		panic(err)
	}
	return out
}

// crypto/hpke takes no ephemeral key, so the sending half of RFC 9180 base
// mode for DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20Poly1305 is
// written out here. crypto/hpke opens what this seals.
func hpkeSeal(recipient *ecdh.PublicKey, ephemeral *ecdh.PrivateKey, info, aad, plaintext []byte) []byte {
	const kem, scheme = "KEM\x00\x20", "HPKE\x00\x20\x00\x01\x00\x03"
	dh, err := ephemeral.ECDH(recipient)
	if err != nil {
		panic(err)
	}
	enc := ephemeral.PublicKey().Bytes()
	sharedSecret := expand(kem, extract(kem, nil, "eae_prk", dh), "shared_secret", append(append([]byte(nil), enc...), recipient.Bytes()...), 32)
	schedule := append(append([]byte{0}, extract(scheme, nil, "psk_id_hash", nil)...), extract(scheme, nil, "info_hash", info)...)
	secret := extract(scheme, sharedSecret, "secret", nil)
	aead, err := chacha20poly1305.New(expand(scheme, secret, "key", schedule, chacha20poly1305.KeySize))
	if err != nil {
		panic(err)
	}
	return aead.Seal(enc, expand(scheme, secret, "base_nonce", schedule, chacha20poly1305.NonceSize), plaintext, aad)
}

type recoveryEntropy struct {
	secret, nonce []byte
	ephemeral     *ecdh.PrivateKey
}

func freshRecoveryEntropy() recoveryEntropy {
	ephemeral, err := ecdh.X25519().GenerateKey(rand.Reader)
	if err != nil {
		panic(err)
	}
	return recoveryEntropy{random(KeyLen), random(NonceLen), ephemeral}
}

func recoveryCopy(root founding.Root, key Key, share []byte, e recoveryEntropy) AsymmetricWrap {
	recipient, err := ecdh.X25519().NewPublicKey(root.RecoveryPublicKey)
	if err != nil {
		panic(err)
	}
	aad := scopeContext(key, root.ID)
	return AsymmetricWrap{
		Encapsulation: hpkeSeal(recipient, e.ephemeral, []byte(recoveryInfo), aad, e.secret),
		Nonce:         e.nonce,
		Ciphertext:    seal(e.secret, aad, share, e.nonce),
	}
}

func RecoveryCopy(root founding.Root, key Key, share []byte) AsymmetricWrap {
	return recoveryCopy(root, key, share, freshRecoveryEntropy())
}

func OpenRecoveryCopy(rootSecret []byte, root founding.Root, key Key, w AsymmetricWrap) ([]byte, error) {
	private, err := hpke.DHKEM(ecdh.X25519()).DeriveKeyPair(derive(rootSecret, recoveryInfo))
	if err != nil {
		panic(err)
	}
	const encLen = 32
	if len(w.Encapsulation) < encLen {
		return nil, ErrSeal
	}
	recipient, err := hpke.NewRecipient(w.Encapsulation[:encLen], private, hpke.HKDFSHA256(), hpke.ChaCha20Poly1305(), []byte(recoveryInfo))
	if err != nil {
		return nil, ErrSeal
	}
	aad := scopeContext(key, root.ID)
	secret, err := recipient.Open(aad, w.Encapsulation[encLen:])
	if err != nil {
		return nil, ErrSeal
	}
	share, err := open(secret, aad, w.Nonce, w.Ciphertext)
	if err != nil {
		return nil, err
	}
	if x, ok := scalar(share); !ok || !bytes.Equal(base(x).Bytes(), key.PublicKey) {
		return nil, ErrShare
	}
	return share, nil
}

func (w AsymmetricWrap) Hash() []byte { return sum(w.Encode()) }

func shareFile(m founding.Master, share, nonce []byte) (name string, content []byte) {
	public := PublicKey(share)
	return hex.EncodeToString(public), symmetricWrap(nonce, seal(m.Machine, public, share, nonce))
}

func ShareFile(m founding.Master, share []byte) (name string, content []byte) {
	return shareFile(m, share, random(NonceLen))
}

func OpenShareFile(m founding.Master, name string, content []byte) ([]byte, error) {
	public, err := hex.DecodeString(name)
	f, ok := fields(content)
	if err != nil || !ok || !bytes.Equal(symmetricWrap(f[1], f[2]), content) {
		return nil, ErrSeal
	}
	share, err := open(m.Machine, public, f[1], f[2])
	if err != nil {
		return nil, err
	}
	if x, ok := scalar(share); !ok || !bytes.Equal(base(x).Bytes(), public) {
		return nil, ErrShare
	}
	return share, nil
}

func slotContext(tenant []byte, node uint64, purpose uint32) []byte {
	out := append(append([]byte(slotDomain), tenant...), 0)
	out = binary.BigEndian.AppendUint64(out, node)
	out = binary.BigEndian.AppendUint32(out, purpose)
	return binary.BigEndian.AppendUint32(out, founding.KeyVersion)
}

func machineSlot(tenant []byte, node uint64, m founding.Master, purpose uint32, nonce []byte) founding.Slot {
	payload := m.Keeper
	if purpose == founding.PurposePrimaryMaster {
		payload = append(append([]byte(nil), m.Key...), m.Identity...)
	}
	aad := slotContext(tenant, node, purpose)
	return founding.Slot{Purpose: purpose, KeyVersion: founding.KeyVersion, Nonce: nonce, Ciphertext: seal(derive(m.Machine, string(aad)), aad, payload, nonce)}
}

func MachineSlots(tenant []byte, node uint64, m founding.Master) []founding.Slot {
	return []founding.Slot{
		machineSlot(tenant, node, m, founding.PurposePrimaryMaster, random(NonceLen)),
		machineSlot(tenant, node, m, founding.PurposeKeeper, random(NonceLen)),
	}
}

func persist(path string, data []byte) error {
	tmp := path + ".new"
	f, err := os.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o600)
	if err != nil {
		return err
	}
	if _, err := f.Write(data); err != nil {
		f.Close()
		return err
	}
	if err := f.Sync(); err != nil {
		f.Close()
		return err
	}
	if err := f.Close(); err != nil {
		return err
	}
	if err := os.Rename(tmp, path); err != nil {
		return err
	}
	dir, err := os.Open(filepath.Dir(path))
	if err != nil {
		return err
	}
	defer dir.Close()
	return dir.Sync()
}

// Write the files before the log that names these public keys: the Rust
// primary refuses to start on an established key whose share file is absent.
func WriteLocal(dataDir string, m founding.Master, shares [][]byte) error {
	dir := filepath.Join(dataDir, ShareDir)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	for _, share := range shares {
		name, content := ShareFile(m, share)
		if err := persist(filepath.Join(dir, name), content); err != nil {
			return err
		}
	}
	return persist(filepath.Join(dataDir, MasterKeyFile), m.Machine)
}
