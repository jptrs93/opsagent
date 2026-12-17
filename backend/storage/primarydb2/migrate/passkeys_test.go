package migrate

import (
	"bytes"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"encoding/json"
	"testing"

	"github.com/fxamacker/cbor/v2"
	"github.com/go-webauthn/webauthn/webauthn"
	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
)

func testCredential(t *testing.T) (old.WebAuthnCredential, *ecdsa.PrivateKey) {
	t.Helper()
	k, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	raw, err := cbor.Marshal(coseKey{Type: 2, Alg: -7, Curve: 1, X: k.X.FillBytes(make([]byte, 32)), Y: k.Y.FillBytes(make([]byte, 32))})
	if err != nil {
		t.Fatal(err)
	}
	id := []byte("credential-id")
	data, err := json.Marshal(webauthn.Credential{ID: id, PublicKey: raw})
	if err != nil {
		t.Fatal(err)
	}
	return old.WebAuthnCredential{ID: id, Data: data}, k
}

func TestImportedCredentials(t *testing.T) {
	c := converter{credentials: map[string]dm.UserKey{}, active: map[uint64][]string{}}
	a, k := testCredential(t)
	changes, err := c.passkeys(7, []old.WebAuthnCredential{a, a}, 10)
	if err != nil || len(changes) != 1 || c.RepeatedCredentials != 1 {
		t.Fatal("duplicate credential", err)
	}
	held := changes[0].Value.(*dm.UserKey)
	pub, _ := k.ECDH()
	if held.UserID != 7 || held.ID != 1 || !bytes.Equal(held.Material.WebAuthnKey.PublicKey, pub.PublicKey().Bytes()) || !bytes.Equal(held.Material.WebAuthnKey.CredentialID, a.ID) {
		t.Fatal("incorrect key binding")
	}
	if next, err := c.passkeys(7, []old.WebAuthnCredential{a}, 11); err != nil || len(next) != 0 {
		t.Fatal("unchanged credential", err)
	}
	if _, err := c.passkeys(8, []old.WebAuthnCredential{a}, 12); err == nil {
		t.Fatal("credential changed owners")
	}
	other, _ := testCredential(t)
	if _, err := c.passkeys(7, []old.WebAuthnCredential{other}, 13); err == nil {
		t.Fatal("credential changed public key")
	}
	revoked, err := c.passkeys(7, nil, 14)
	if err != nil || len(revoked) != 1 || held.RevokedAt != nil || revoked[0].Header.Version != 2 || *revoked[0].Value.(*dm.UserKey).RevokedAt != 14 {
		t.Fatal("incorrect revocation", err)
	}
	if _, err := c.passkeys(7, []old.WebAuthnCredential{a}, 15); err == nil {
		t.Fatal("revoked credential restored")
	}
	a.Data = []byte("broken")
	if _, err := publicKey(a); err == nil {
		t.Fatal("invalid WebAuthn input accepted")
	}
}
