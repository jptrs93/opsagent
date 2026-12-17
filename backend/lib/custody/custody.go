// Package custody is the Standard secret custody suite of the storage format
// after the migration. Each derivation matches rust/crates/custody and the
// vault of rust/crates/auth byte for byte: custody_test.go and
// rust/crates/auth/tests/go_custody.rs pin the same constants.
package custody

import (
	"bytes"
	"crypto/hkdf"
	"crypto/rand"
	"crypto/sha256"
	"crypto/sha512"
	"encoding/binary"
	"errors"

	"github.com/gtank/ristretto255"
	"golang.org/x/crypto/chacha20poly1305"
)

const (
	suite         = "OpenDeploy/custody/ristretto255-xchacha20poly1305/v3"
	suiteStandard = 1
	originDomain  = "OpenDeploy/custody-origin/v1"

	KeyLen    = 32
	NonceLen  = chacha20poly1305.NonceSizeX
	OriginLen = 32
)

var (
	ErrEmptyValue = errors.New("custody: a custodial value is not empty")
	ErrWrap       = errors.New("custody: the key wrap or its proof is not valid")
	ErrShare      = errors.New("custody: the share is not the private key of this custody key")
	ErrSeal       = errors.New("custody: the seal does not open")
)

type Key struct {
	Cluster   []byte  `json:"cluster"`
	ID        uint64  `json:"id"`
	SpaceID   *uint64 `json:"space_id"`
	Epoch     uint64  `json:"epoch"`
	PublicKey []byte  `json:"public_key"`
}

type Wrap struct {
	Point      []byte `json:"point"`
	Ciphertext []byte `json:"ciphertext"`
	Challenge  []byte `json:"challenge"`
	Response   []byte `json:"response"`
	Origin     []byte `json:"origin"`
}

type Parts struct {
	Key            Key    `json:"custody"`
	EncryptedValue []byte `json:"encrypted_value"`
	Wrap           Wrap   `json:"wrap"`
}

func random(n int) []byte {
	b := make([]byte, n)
	rand.Read(b)
	return b
}

func sum(parts ...[]byte) []byte {
	h := sha256.New()
	for _, p := range parts {
		h.Write(p)
	}
	return h.Sum(nil)
}

func hash(domain string, parts ...[]byte) []byte {
	h := sha256.New()
	h.Write([]byte(suite))
	for _, p := range append([][]byte{[]byte(domain)}, parts...) {
		h.Write(binary.BigEndian.AppendUint64(nil, uint64(len(p))))
		h.Write(p)
	}
	return h.Sum(nil)
}

func wide(b []byte) *ristretto255.Scalar {
	s, err := ristretto255.NewScalar().SetUniformBytes(b)
	if err != nil {
		panic(err)
	}
	return s
}

func base(s *ristretto255.Scalar) *ristretto255.Element {
	return ristretto255.NewElement().ScalarBaseMult(s)
}

func mul(s *ristretto255.Scalar, p *ristretto255.Element) *ristretto255.Element {
	return ristretto255.NewElement().ScalarMult(s, p)
}

func point(b []byte) (*ristretto255.Element, bool) {
	p, err := ristretto255.NewElement().SetCanonicalBytes(b)
	return p, err == nil && p.Equal(ristretto255.NewIdentityElement()) == 0
}

func scalar(b []byte) (*ristretto255.Scalar, bool) {
	s, err := ristretto255.NewScalar().SetCanonicalBytes(b)
	return s, err == nil
}

func held(share []byte) *ristretto255.Scalar {
	s, ok := scalar(share)
	if !ok {
		panic("custody: a share is a canonical scalar")
	}
	return s
}

func shared(p *ristretto255.Element, context []byte) []byte {
	key, err := hkdf.Key(sha256.New, p.Bytes(), []byte(suite), string(context), KeyLen)
	if err != nil {
		panic(err)
	}
	return key
}

func seal(key, aad, plaintext, nonce []byte) []byte {
	aead, err := chacha20poly1305.NewX(key)
	if err != nil {
		panic(err)
	}
	return aead.Seal(nil, nonce, plaintext, aad)
}

func open(key, aad, nonce, ciphertext []byte) ([]byte, error) {
	aead, err := chacha20poly1305.NewX(key)
	if err != nil {
		panic(err)
	}
	if len(nonce) != NonceLen {
		return nil, ErrSeal
	}
	plain, err := aead.Open(nil, nonce, ciphertext, aad)
	if err != nil {
		return nil, ErrSeal
	}
	return plain, nil
}

func challenge(domain string, context []byte, points ...*ristretto255.Element) *ristretto255.Scalar {
	h := sha512.New()
	h.Write(hash(domain, context))
	for _, p := range points {
		h.Write(p.Bytes())
	}
	return wide(h.Sum(nil))
}

func (p Parts) context() []byte {
	w := p.Wrap
	return hash("wrap", p.Key.Encode(), sum(p.EncryptedValue), w.Point, nil, w.Origin)
}

func (p Parts) valueContext() []byte {
	return hash("value", p.Key.Encode(), p.Wrap.Origin)
}

// The Standard suite has one base. The second point of the transcript is
// the identity on both sides.
func (p Parts) writerChallenge(context []byte, v, t *ristretto255.Element) *ristretto255.Scalar {
	identity := ristretto255.NewIdentityElement()
	transcript := hash("writer ciphertext", context, p.Wrap.Ciphertext)
	return challenge("writer proof", transcript, v, identity, t, identity)
}

func GenerateShare() []byte { return wide(random(64)).Bytes() }

func PublicKey(share []byte) []byte { return base(held(share)).Bytes() }

type entropy struct {
	dek, valueNonce, ephemeral, wrapNonce, commitment []byte
}

func freshEntropy() entropy {
	return entropy{random(KeyLen), random(NonceLen), random(64), random(NonceLen), random(64)}
}

func encrypt(key Key, origin, plaintext []byte, e entropy) Parts {
	p := Parts{Key: key, Wrap: Wrap{Origin: origin}}
	p.EncryptedValue = append(append([]byte(nil), e.valueNonce...), seal(e.dek, p.valueContext(), plaintext, e.valueNonce)...)
	r := wide(e.ephemeral)
	v := base(r)
	p.Wrap.Point = v.Bytes()
	u, ok := point(key.PublicKey)
	if !ok {
		panic("custody: the custody key has no public key")
	}
	context := p.context()
	p.Wrap.Ciphertext = append(append([]byte(nil), e.wrapNonce...), seal(shared(mul(r, u), context), context, e.dek, e.wrapNonce)...)
	k := wide(e.commitment)
	c := p.writerChallenge(context, v, base(k))
	p.Wrap.Challenge = c.Bytes()
	p.Wrap.Response = ristretto255.NewScalar().Add(k, ristretto255.NewScalar().Multiply(c, r)).Bytes()
	return p
}

// Encrypt refuses an empty value: the Rust primary opens no custodial value
// of 40 bytes or fewer, which is the nonce and the tag alone.
func Encrypt(key Key, origin, plaintext []byte) (Parts, error) {
	if len(plaintext) == 0 {
		return Parts{}, ErrEmptyValue
	}
	if len(origin) != OriginLen {
		panic("custody: an origin is 32 bytes")
	}
	return encrypt(key, origin, plaintext, freshEntropy()), nil
}

func (p Parts) ephemeral() (*ristretto255.Element, error) {
	w := p.Wrap
	if len(p.EncryptedValue) <= NonceLen+chacha20poly1305.Overhead || len(w.Ciphertext) != NonceLen+KeyLen+chacha20poly1305.Overhead {
		return nil, ErrWrap
	}
	_, established := point(p.Key.PublicKey)
	v, onCurve := point(w.Point)
	c, canonicalChallenge := scalar(w.Challenge)
	z, canonicalResponse := scalar(w.Response)
	if !established || !onCurve || !canonicalChallenge || !canonicalResponse {
		return nil, ErrWrap
	}
	t := ristretto255.NewElement().Subtract(base(z), mul(c, v))
	if p.writerChallenge(p.context(), v, t).Equal(c) != 1 {
		return nil, ErrWrap
	}
	return v, nil
}

func (p Parts) Valid() bool {
	_, err := p.ephemeral()
	return err == nil
}

func (p Parts) Open(share []byte) ([]byte, error) {
	x, ok := scalar(share)
	if !ok || !bytes.Equal(base(x).Bytes(), p.Key.PublicKey) {
		return nil, ErrShare
	}
	v, err := p.ephemeral()
	if err != nil {
		return nil, err
	}
	context := p.context()
	w := p.Wrap.Ciphertext
	dek, err := open(shared(mul(x, v), context), context, w[:NonceLen], w[NonceLen:])
	if err != nil {
		return nil, err
	}
	return open(dek, p.valueContext(), p.EncryptedValue[:NonceLen], p.EncryptedValue[NonceLen:])
}

func (p Parts) WrapHash() []byte { return sum(p.Wrap.Encode()) }

func PartHashes(keyID uint64, encryptedValue, wrapHash []byte) [3][]byte {
	return [3][]byte{sum(binary.AppendUvarint(nil, keyID)), sum(encryptedValue), wrapHash}
}

func ContentHash(keyID uint64, encryptedValue, wrapHash []byte) []byte {
	h := PartHashes(keyID, encryptedValue, wrapHash)
	return hash("content", h[0], h[1], h[2])
}

// header is the encoded event header of the write and firstMutation the
// hash of its first mutation as the author states it: the secret with
// neither a value nor a seal, and with id 0 in the header and in the secret
// where the leader assigns the id.
func Origin(header, firstMutation []byte) []byte {
	return sum([]byte(originDomain), sum(header), make([]byte, 8), firstMutation)
}
