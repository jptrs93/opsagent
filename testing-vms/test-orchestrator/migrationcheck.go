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
	"time"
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

type rehearsalReport struct {
	Stage   string         `json:"stage"`
	Reason  string         `json:"reason"`
	Cut     int64          `json:"cut"`
	Blocks  uint64         `json:"blocks"`
	Secrets map[string]int `json:"secrets"`
}

type migrationStatus struct {
	Migrated bool   `json:"migrated"`
	TenantID string `json:"tenant_id"`
	Cut      int64  `json:"cut"`
	Through  int64  `json:"through"`
	Blocks   uint64 `json:"blocks"`
	Head     int64  `json:"head"`
}

func (c *config) migrationStatus() (migrationStatus, error) {
	var status migrationStatus
	out, err := c.vmOutput(c.PrimaryName, "sudo", "opendeploy", "primary", "migration-status")
	if err != nil {
		return status, fmt.Errorf("reading the migration status: %w\n%s", err, out)
	}
	if err := json.Unmarshal([]byte(out), &status); err != nil {
		return status, fmt.Errorf("the migration status is not JSON: %w\n%s", err, out)
	}
	return status, nil
}

// level waits until the next format holds the write log to its head. The
// two are read one after the other while the primary writes, so a block
// can commit between the reads.
func (c *config) migrationLevel(after int64) (migrationStatus, error) {
	var status migrationStatus
	var err error
	for range 30 {
		if status, err = c.migrationStatus(); err != nil {
			return status, err
		}
		if status.Migrated && status.Through == status.Head && status.Head > after {
			return status, nil
		}
		time.Sleep(time.Second)
	}
	return status, fmt.Errorf("the next format does not reach a head of the write log past block %d: %+v", after, status)
}

func (c *config) storageMigrationChecks() error {
	return c.step("storage migration checks", "a rehearsal on the primary, the migration at a start and each block after it", func() error {
		out, err := c.vmOutput(c.PrimaryName, "sudo", "opendeploy", "primary", "rehearse-migration")
		if err != nil {
			return fmt.Errorf("rehearsing the migration: %w\n%s", err, out)
		}
		var rehearsal rehearsalReport
		if err := json.Unmarshal([]byte(out), &rehearsal); err != nil {
			return fmt.Errorf("the rehearsal report is not JSON: %w\n%s", err, out)
		}
		if rehearsal.Stage != "following" || rehearsal.Secrets["custodial"] == 0 || rehearsal.Secrets["system"] == 0 {
			return fmt.Errorf("the rehearsal reads %+v", rehearsal)
		}
		if out, err := c.vmOutput(c.PrimaryName, "sudo", "bash", "-c", "ls /var/lib/opendeploy | grep -c '^\\.rehearsal' || true"); err != nil || strings.TrimSpace(out) != "0" {
			return fmt.Errorf("the rehearsal left its directory behind: %v\n%s", err, out)
		}
		if out, err := c.vmOutput(c.PrimaryName, "sudo", "systemctl", "restart", "opendeploy"); err != nil {
			return fmt.Errorf("restarting the primary: %w\n%s", err, out)
		}
		if err := c.waitForHealthz(c.PrimaryName); err != nil {
			return err
		}
		first, err := c.migrationLevel(0)
		if err != nil {
			return err
		}
		later, err := c.migrationLevel(first.Head)
		if err != nil {
			return err
		}
		if later.Cut != first.Cut || later.TenantID != first.TenantID || later.Blocks <= first.Blocks {
			return fmt.Errorf("after more blocks the migration reads %+v, from %+v", later, first)
		}
		if out, err := c.vmOutput(c.PrimaryName, "sudo", "bash", "-c", "set -eu; cd /var/lib/opendeploy/next/data; test -s master.key; test -s log.id; ls custody | wc -l; ls *.log | wc -l"); err != nil {
			return fmt.Errorf("the data directory of the next format is incomplete: %w\n%s", err, out)
		}
		logf("storage migration: tenant %s, cut %d, %d blocks through block %d", later.TenantID[:12], later.Cut, later.Blocks, later.Through)
		return nil
	})
}
