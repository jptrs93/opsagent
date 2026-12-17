package founding

import "crypto/rand"

type Sealed struct {
	SmkVersion uint32 `json:"smk_version"`
	Nonce      []byte `json:"nonce"`
	Ciphertext []byte `json:"ciphertext"`
}

// The recovery slots are bound to TenantID, so the migration founds the
// cluster on exactly this statement.
type Prepared struct {
	Nonce                  []byte `json:"nonce"`
	Root                   Root   `json:"root"`
	RootSigningPublicKey   []byte `json:"root_signing_public_key"`
	LeaderNodeID           uint64 `json:"leader_node_id"`
	LeaderSigningPublicKey []byte `json:"leader_signing_public_key"`
	TenantID               []byte `json:"tenant_id"`
	RecoverySlots          []Slot `json:"recovery_slots"`
	SealedMaster           Sealed `json:"sealed_master"`
}

func (p Prepared) Statement() Statement {
	return Statement{
		Nonce:                p.Nonce,
		RootCommitment:       p.Root.Commitment(),
		LeaderNodeID:         p.LeaderNodeID,
		LeaderSigningKey:     p.LeaderSigningPublicKey,
		RootSigningPublicKey: p.RootSigningPublicKey,
	}
}

func Prepare(code string, leaderNodeID uint64, seal func(master []byte) Sealed) Prepared {
	salt := make([]byte, SaltLen)
	rand.Read(salt)
	nonce := make([]byte, KeyLen)
	rand.Read(nonce)
	secret := RootSecret(code, salt)
	master := GenerateMaster()
	p := Prepared{
		Nonce:                  nonce,
		Root:                   DeriveRoot(secret, salt),
		RootSigningPublicKey:   FounderPublicKey(code),
		LeaderNodeID:           leaderNodeID,
		LeaderSigningPublicKey: master.SigningPublicKey(),
		SealedMaster:           seal(master.Bytes()),
	}
	p.TenantID = p.Statement().TenantID()
	p.RecoverySlots = RecoverySlots(p.TenantID, secret, master)
	return p
}
