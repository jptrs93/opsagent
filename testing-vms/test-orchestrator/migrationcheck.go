package main

import (
	"bytes"
	"crypto/ed25519"
	"crypto/hkdf"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"strings"
)

const workerSigningKeyScript = `set -eu
fail() { echo "FAIL: $*" >&2; exit 1; }
DIR=/var/lib/opendeploy/member
GOT="$(stat -c '%a %u' "$DIR")"
[ "$GOT" = "700 0" ] || fail "$DIR is mode and owner '$GOT', want '700 0'"
GOT="$(stat -c '%a %u %s' "$DIR/signing.key")"
[ "$GOT" = "600 0 32" ] || fail "$DIR/signing.key is mode, owner and size '$GOT', want '600 0 32'"
base64 -w0 "$DIR/signing.key"
`

const foundingMaterialScript = `set -eu
systemctl stop opendeploy
trap 'systemctl start opendeploy' EXIT
opendeploy primary founding-material
`

type foundingMaterial struct {
	Nonce                 []byte            `json:"nonce"`
	RootCommitment        []byte            `json:"root_commitment"`
	RootSigningPublicKey  []byte            `json:"root_signing_public_key"`
	NodeSigningPublicKeys map[uint64][]byte `json:"node_signing_public_keys"`
	TenantID              []byte            `json:"tenant_id"`
	RecoverySlots         []json.RawMessage `json:"recovery_slots"`
}

// The Rust worker derives its signing key from the seed the same way.
func nodeSigningPublicKey(seed []byte) ([]byte, error) {
	key, err := hkdf.Key(sha256.New, seed, []byte("OpenDeploy/vault/v1"), "node signature", ed25519.SeedSize)
	if err != nil {
		return nil, err
	}
	return ed25519.NewKeyFromSeed(key).Public().(ed25519.PublicKey), nil
}

func (c *config) migrationPreparationChecks() error {
	return c.step("migration preparation checks", "worker signing keys on disk and the founding material the primary holds", func() error {
		var want [][]byte
		for _, vm := range []string{c.SecondaryName, c.Secondary2Name} {
			out, err := c.vmOutput(vm, "sudo", "bash", "-c", workerSigningKeyScript)
			if err != nil {
				return fmt.Errorf("%s: %w\n%s", vm, err, out)
			}
			seed, err := base64.StdEncoding.DecodeString(strings.TrimSpace(out))
			if err != nil {
				return fmt.Errorf("%s: reading the signing seed: %w", vm, err)
			}
			key, err := nodeSigningPublicKey(seed)
			if err != nil {
				return err
			}
			want = append(want, key)
		}
		if out, err := c.vmOutput(c.PrimaryName, "sudo", "bash", "-c", "test ! -e /var/lib/opendeploy/member"); err != nil {
			return fmt.Errorf("the primary holds a worker signing key directory: %w\n%s", err, out)
		}
		out, err := c.vmOutput(c.PrimaryName, "sudo", "bash", "-c", foundingMaterialScript)
		if err != nil {
			return fmt.Errorf("printing the founding material: %w\n%s", err, out)
		}
		if err := c.waitForHealthz(c.PrimaryName); err != nil {
			return err
		}
		var material foundingMaterial
		if err := json.Unmarshal([]byte(out), &material); err != nil {
			return fmt.Errorf("the founding material is not JSON: %w\n%s", err, out)
		}
		for name, value := range map[string][]byte{"nonce": material.Nonce, "root_commitment": material.RootCommitment, "root_signing_public_key": material.RootSigningPublicKey, "tenant_id": material.TenantID} {
			if len(value) != 32 {
				return fmt.Errorf("founding material: %s holds %d bytes, want 32", name, len(value))
			}
		}
		if len(material.RecoverySlots) != 2 {
			return fmt.Errorf("founding material: %d recovery slots, want 2", len(material.RecoverySlots))
		}
		if len(material.NodeSigningPublicKeys) != 3 {
			return fmt.Errorf("founding material: signing keys of %d nodes, want the primary and two workers", len(material.NodeSigningPublicKeys))
		}
		for i, key := range want {
			found := false
			for _, held := range material.NodeSigningPublicKeys {
				found = found || bytes.Equal(held, key)
			}
			if !found {
				return fmt.Errorf("founding material: the key of the seed on worker %d is not among the node keys", i+1)
			}
		}
		logf("migration preparation: tenant %x, %d node keys", material.TenantID[:6], len(material.NodeSigningPublicKeys))
		return nil
	})
}
