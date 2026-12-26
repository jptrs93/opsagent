// Package machinekey holds the AEAD that seals what a node keeps for itself
// under its machine key. The Rust worker derives the key from the seed of
// the node and hands it to this process, which keeps it in memory.
package machinekey

import (
	"crypto/rand"

	"golang.org/x/crypto/chacha20poly1305"
)

// KeyLen is the size of a machine key, fixed by the AEAD that consumes it.
const KeyLen = chacha20poly1305.KeySize

// Seal encrypts plaintext under key. aad is bound into the tag, so a ciphertext
// cannot be moved to a different logical slot than the one it was sealed for.
func Seal(key, plaintext, aad []byte) (ciphertext, nonce []byte, err error) {
	aead, err := chacha20poly1305.NewX(key)
	if err != nil {
		return nil, nil, err
	}
	nonce = make([]byte, aead.NonceSize())
	if _, err := rand.Read(nonce); err != nil {
		return nil, nil, err
	}
	return aead.Seal(nil, nonce, plaintext, aad), nonce, nil
}

// Open reverses Seal.
func Open(key, ciphertext, nonce, aad []byte) ([]byte, error) {
	aead, err := chacha20poly1305.NewX(key)
	if err != nil {
		return nil, err
	}
	return aead.Open(nil, nonce, ciphertext, aad)
}
