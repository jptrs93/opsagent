package custody

import (
	"crypto/ed25519"
	"crypto/hkdf"
	"crypto/hmac"
	"crypto/sha256"
	"crypto/x509"
	"encoding/hex"

	"github.com/jptrs93/opsagent/backend/lib/founding"
)

// MemberIdentifier is the identifier the Rust primary derives for its own
// node from its master: local_member of rust/crates/primary/src/storage.rs.
func MemberIdentifier(m founding.Master) string {
	seed, err := hkdf.Key(sha256.New, m.Identity, []byte("OpenDeploy/vault/v1"), "self-hosted member identity", 32)
	if err != nil {
		panic(err)
	}
	mac := hmac.New(sha256.New, seed)
	mac.Write([]byte("opendeploy:primary-local-member:v1"))
	spki, err := x509.MarshalPKIXPublicKey(ed25519.NewKeyFromSeed(mac.Sum(nil)).Public())
	if err != nil {
		panic(err)
	}
	sum := sha256.Sum256(spki)
	return hex.EncodeToString(sum[:])
}
