package founding

import (
	"bytes"
	"encoding/hex"
	"os"
	"path/filepath"
	"testing"
)

const vectorCode = "AAAAA-BBBBB-CCCCC-DDDDD-EEEEE-FFFFF-GGGGG-HHHHH-IIIII-JJJJJ-KK"

func fill(b byte, n int) []byte { return bytes.Repeat([]byte{b}, n) }

func vectorMaster() Master {
	return Master{Key: fill(0x11, 32), Keeper: fill(0x22, 32), Machine: fill(0x33, 32), Identity: fill(0x44, 32)}
}

func vectorSalt() []byte {
	salt := make([]byte, SaltLen)
	for i := range salt {
		salt[i] = byte(i + 1)
	}
	return salt
}

// rust/crates/auth/src/vault/tests.rs holds the same constants and opens
// these slots: founding_material_of_the_go_preparation_opens.
func TestMaterialMatchesTheRustDerivations(t *testing.T) {
	secret := RootSecret(vectorCode, vectorSalt())
	root := DeriveRoot(secret, vectorSalt())
	m := vectorMaster()
	st := Statement{Nonce: fill(0x55, 32), RootCommitment: root.Commitment(), LeaderNodeID: 2, LeaderSigningKey: m.SigningPublicKey(), RootSigningPublicKey: FounderPublicKey(vectorCode)}
	tenant := st.TenantID()
	for _, v := range []struct {
		name string
		got  []byte
		want string
	}{
		{"root secret", secret, "f08a76657b280d7a93eb1006a7120a421aa00bba5f6e3d38e9f221df228bd2f7"},
		{"root record", root.Encode(), "080112100102030405060708090a0b0c0d0e0f101a2408021220a735fb21b601090034867263fbe027d50df176655930b067e6e73cffd3591038200132207e8ec3c54ce04ac0fb8421729caa3eb45f086881311d30c6d35e93b6d89cf4ea"},
		{"root commitment", root.Commitment(), "39d5b0bbe354db3b1ec706ad99bd457f533c3a91742ac8eb191887def03c6a9e"},
		{"founder key", st.RootSigningPublicKey, "108fdc02578e95e2b21ea3305fab7630d9b79e51ddb860da6d6363c848f3b889"},
		{"leader key", st.LeaderSigningKey, "4d657f4b58b5e220cfa4449355953be6de375987a4d8b6595c7cc232e9caadab"},
		{"node key", NodeSigningPublicKey(fill(0x88, 32)), "9d5a3b9112312c0b3c0c8188fa560acde63f309b7256d4325df7ebf9fe49661f"},
		{"tenant id", tenant, "2c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a"},
		{"primary master slot", sealSlot(tenant, true, RootID, secret, m, PurposePrimaryMaster, fill(0x66, 24)).Ciphertext, "974820ccd2b4d19bdafc3931f320a93b15b52162c5c44c54580b1593721de4547aa5d2da06438e18dff2f40a3e63e7449c7f0ad6616237b89818e1783884de5abb0f5505f384104dfa89fb4b3952f3ba"},
		{"keeper slot", sealSlot(tenant, true, RootID, secret, m, PurposeKeeper, fill(0x77, 24)).Ciphertext, "7b6127d6b9c3d02d882706fcf20ade13b3e8f4a6adba0fe3d605cdfa4e3572bc248bde679698ffe89291f350bf468fca"},
	} {
		if got := hex.EncodeToString(v.got); got != v.want {
			t.Errorf("%s = %s, want %s", v.name, got, v.want)
		}
	}
}

func TestCodeIsReadInAnyWrittenForm(t *testing.T) {
	typed := "  aaaaa bbbbb ccccc ddddd eeeee fffff ggggg hhhhh iiiii jjjjj kk\n"
	if !bytes.Equal(RootSecret(typed, vectorSalt()), RootSecret(vectorCode, vectorSalt())) {
		t.Error("root secret differs for the typed form")
	}
	if !bytes.Equal(FounderPublicKey(typed), FounderPublicKey(vectorCode)) {
		t.Error("founder key differs for the typed form")
	}
}

func TestRecoverySlotsOpenForTheRootAlone(t *testing.T) {
	secret, tenant, m := fill(1, 32), fill(2, 32), GenerateMaster()
	slots := RecoverySlots(tenant, secret, m)
	key, keeper, identity, err := OpenRecoverySlots(tenant, secret, slots)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(key, m.Key) || !bytes.Equal(keeper, m.Keeper) || !bytes.Equal(identity, m.Identity) {
		t.Error("the slots opened to another master")
	}
	if _, _, _, err := OpenRecoverySlots(fill(3, 32), secret, slots); err == nil {
		t.Error("the slots opened for another tenant")
	}
	if _, _, _, err := OpenRecoverySlots(tenant, fill(4, 32), slots); err == nil {
		t.Error("the slots opened for another root secret")
	}
	if !bytes.Equal(MasterFromBytes(m.Bytes()).Machine, m.Machine) {
		t.Error("the master does not survive its encoding")
	}
}

func TestNodeKeyIsMadeOnceWhereTheRustWorkerReadsIt(t *testing.T) {
	dir := t.TempDir()
	seed, err := EstablishNodeKey(dir)
	if err != nil {
		t.Fatal(err)
	}
	held, err := os.ReadFile(filepath.Join(dir, "member", "signing.key"))
	if err != nil || !bytes.Equal(held, seed) || len(seed) != 32 {
		t.Fatalf("held %x, made %x: %v", held, seed, err)
	}
	info, _ := os.Stat(filepath.Join(dir, "member", "signing.key"))
	if info.Mode().Perm() != 0o600 {
		t.Errorf("mode %v", info.Mode().Perm())
	}
	again, err := EstablishNodeKey(dir)
	if err != nil || !bytes.Equal(again, seed) {
		t.Errorf("second call made %x: %v", again, err)
	}
	if err := os.WriteFile(filepath.Join(dir, "member", "signing.key"), []byte("short"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := EstablishNodeKey(dir); err == nil {
		t.Error("a short file was read as a seed")
	}
}

func TestPreparedMaterialIsOneFounding(t *testing.T) {
	var master []byte
	p := Prepare(vectorCode, 2, func(m []byte) Sealed {
		master = m
		return Sealed{SmkVersion: 1}
	})
	if !bytes.Equal(p.Root.RecoveryPublicKey, DeriveRoot(RootSecret(vectorCode, p.Root.KdfSalt), p.Root.KdfSalt).RecoveryPublicKey) {
		t.Error("the root record is not the one of the code and its salt")
	}
	m := MasterFromBytes(master)
	if !bytes.Equal(p.LeaderSigningPublicKey, m.SigningPublicKey()) {
		t.Error("the leader key is not the key of the master's identity")
	}
	key, keeper, identity, err := OpenRecoverySlots(p.Statement().TenantID(), RootSecret(vectorCode, p.Root.KdfSalt), p.RecoverySlots)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(key, m.Key) || !bytes.Equal(keeper, m.Keeper) || !bytes.Equal(identity, m.Identity) {
		t.Error("the recovery slots hold another master")
	}
	if !bytes.Equal(p.TenantID, p.Statement().TenantID()) {
		t.Error("the tenant id is not the digest of the statement")
	}
	if bytes.Equal(Prepare(vectorCode, 2, func([]byte) Sealed { return Sealed{} }).TenantID, p.TenantID) {
		t.Error("two preparations found the same tenant")
	}
}
