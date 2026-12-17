package migrate

import (
	"bytes"
	"crypto/ecdh"
	"encoding/json"
	"errors"
	"fmt"

	"github.com/fxamacker/cbor/v2"
	"github.com/go-webauthn/webauthn/webauthn"
	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
)

type coseKey struct {
	Type  int    `cbor:"1,keyasint"`
	Alg   int    `cbor:"3,keyasint"`
	Curve int    `cbor:"-1,keyasint"`
	X     []byte `cbor:"-2,keyasint"`
	Y     []byte `cbor:"-3,keyasint"`
}

func publicKey(a old.WebAuthnCredential) ([]byte, error) {
	var credential webauthn.Credential
	if err := json.Unmarshal(a.Data, &credential); err != nil {
		return nil, errors.New("invalid WebAuthn credential")
	}
	if len(a.ID) == 0 || !bytes.Equal(a.ID, credential.ID) {
		return nil, errors.New("credential ID mismatch")
	}
	var key coseKey
	if err := cbor.Unmarshal(credential.PublicKey, &key); err != nil {
		return nil, errors.New("invalid COSE key")
	}
	if key.Type != 2 || key.Alg != -7 || key.Curve != 1 || len(key.X) != 32 || len(key.Y) != 32 {
		return nil, errors.New("expected ES256 P-256 credential")
	}
	point := append(append([]byte{4}, key.X...), key.Y...)
	if _, err := ecdh.P256().NewPublicKey(point); err != nil {
		return nil, errors.New("invalid P-256 point")
	}
	return point, nil
}

// Counter and last-use updates leave the permanent key unchanged.
func (c *converter) passkeys(id uint64, credentials []old.WebAuthnCredential, at int64) ([]dm.Mutation, error) {
	var changes []dm.Mutation
	var current []string
	seen := make(map[string]bool)
	for _, a := range credentials {
		point, err := publicKey(a)
		if err != nil {
			return nil, fmt.Errorf("user %d: %w", id, err)
		}
		name := string(a.ID)
		if k, ok := c.credentials[name]; ok {
			if k.UserID != id || k.RevokedAt != nil || !bytes.Equal(k.Material.WebAuthnKey.PublicKey, point) {
				return nil, fmt.Errorf("user %d: conflicting or revoked credential", id)
			}
		} else {
			c.UserKeys++
			k := dm.UserKey{ID: c.UserKeys, UserID: id, Material: dm.UserKeyMaterial{
				WebAuthnKey: &dm.WebAuthnKey{CredentialID: a.ID, PublicKey: point},
			}}
			c.credentials[name] = k
			changes = append(changes, create(&k))
		}
		if seen[name] {
			c.RepeatedCredentials++
			continue
		}
		seen[name] = true
		current = append(current, name)
	}
	for _, name := range c.active[id] {
		if seen[name] {
			continue
		}
		k := c.credentials[name]
		k.RevokedAt = &at
		c.credentials[name] = k
		change := create(&k)
		change.Header.Kind = dm.MutationKindUpdate
		change.Header.Version = 2
		changes = append(changes, change)
		c.RevokedKeys++
	}
	c.active[id] = current
	return changes, nil
}
