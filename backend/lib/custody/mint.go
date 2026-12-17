package custody

import (
	"crypto/ed25519"
	"encoding/binary"

	"github.com/gtank/ristretto255"

	"github.com/jptrs93/opsagent/backend/lib/founding"
)

const (
	mintDomain      = "OpenDeploy/custody-mint/v1"
	nodeWriteDomain = "OpenDeploy/node-write/v1"

	schemeHpkeX25519          = 2
	authorKindNode            = 2
	mutationKindCreate        = 1
	typeCustodianContribution = 41
	operationAcquireCustody   = 0x0002_0016
)

type MintTerms struct {
	Cluster         []byte  `json:"cluster"`
	Leader          uint64  `json:"leader"`
	LeadershipEpoch uint64  `json:"leadership_epoch"`
	AssignmentID    uint64  `json:"assignment_id"`
	KeyID           uint64  `json:"key_id"`
	SpaceID         *uint64 `json:"space_id"`
	KeyEpoch        uint64  `json:"key_epoch"`
	RootID          uint64  `json:"root_id"`
	RecoveryKeyHash []byte  `json:"recovery_key_hash"`
	Attempt         []byte  `json:"attempt"`
}

type ShareProof struct {
	Challenge []byte `json:"challenge"`
	Response  []byte `json:"response"`
}

type Contribution struct {
	Terms          MintTerms  `json:"terms"`
	OfferSignature []byte     `json:"offer_signature"`
	CustodianPoint []byte     `json:"custodian_point"`
	Proof          ShareProof `json:"proof"`
	RecoveryHash   []byte     `json:"recovery_hash"`
}

type Minted struct {
	Key          Key            `json:"key"`
	Recovery     AsymmetricWrap `json:"recovery"`
	Contribution Contribution   `json:"contribution"`
}

func (t MintTerms) Digest() []byte { return sum([]byte(mintDomain), t.Encode()) }

func possession(share, context, commitment []byte) ShareProof {
	x, k := held(share), wide(commitment)
	c := challenge("possession", context, base(x), base(k))
	return ShareProof{Challenge: c.Bytes(), Response: ristretto255.NewScalar().Add(k, ristretto255.NewScalar().Multiply(c, x)).Bytes()}
}

type mintEntropy struct {
	share, attempt, commitment []byte
	recovery                   recoveryEntropy
}

func mint(m founding.Master, root founding.Root, pending Key, leader, leadershipEpoch, assignment uint64, e mintEntropy) ([]byte, Minted) {
	share := wide(e.share).Bytes()
	key := pending
	key.PublicKey = PublicKey(share)
	recovery := recoveryCopy(root, key, share, e.recovery)
	terms := MintTerms{
		Cluster:         key.Cluster,
		Leader:          leader,
		LeadershipEpoch: leadershipEpoch,
		AssignmentID:    assignment,
		KeyID:           key.ID,
		SpaceID:         key.SpaceID,
		KeyEpoch:        key.Epoch,
		RootID:          root.ID,
		RecoveryKeyHash: sum(blob(present(nil, 1, schemeHpkeX25519), 2, root.RecoveryPublicKey)),
		Attempt:         e.attempt,
	}
	return share, Minted{Key: key, Recovery: recovery, Contribution: Contribution{
		Terms:          terms,
		OfferSignature: ed25519.Sign(signer(m), terms.Digest()),
		CustodianPoint: key.PublicKey,
		Proof:          possession(share, e.attempt, e.commitment),
		RecoveryHash:   recovery.Hash(),
	}}
}

// The Rust primary verifies the offer against the control statement of the
// block that holds it: leader is the leader of that statement, m its
// master and leadershipEpoch its sequence. pending has no public key.
func Mint(m founding.Master, root founding.Root, pending Key, leader, leadershipEpoch, assignment uint64) (share []byte, minted Minted) {
	return mint(m, root, pending, leader, leadershipEpoch, assignment, mintEntropy{random(64), random(KeyLen), random(64), freshRecoveryEntropy()})
}

func (c Contribution) writeDigest(node uint64, authorTime int64) []byte {
	header := present(present(present(nil, 1, typeCustodianContribution), 2, mutationKindCreate), 4, 1)
	mutation := blob(blob(nil, 1, header), 2, blob(nil, 1, c.Encode()))
	write := number(present(nil, 1, authorKindNode), 2, node)
	write = number(write, 4, zigzag(authorTime))
	write = blob(write, 5, append(binary.AppendUvarint(nil, uint64(len(mutation))), mutation...))
	return sum([]byte(nodeWriteDomain), c.Terms.Cluster, binary.BigEndian.AppendUint32(nil, operationAcquireCustody), write)
}

// The signature holds for one event header alone: author kind node, the
// node of m as author, no session and authorTime as its author time.
func SignContribution(m founding.Master, c Contribution, node uint64, authorTime int64) []byte {
	return ed25519.Sign(signer(m), c.writeDigest(node, authorTime))
}
