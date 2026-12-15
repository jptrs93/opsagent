// The key at the root of the authority of a cluster. Built on 2026-12-07
// without signatures. See docs/engineering/secrets.md, The root key.
//
// - A root key is an entity of the core stream. The key itself is held
//   nowhere: the entity holds the secrets master key wrapped under the
//   Argon2id key derived from the key with kdf_salt.
// - The primary is trusted to check a key: a key is the root key when it
//   opens the wrap of a root key that is not revoked. Such a key creates a
//   cluster admin, recovers one, unlocks the secrets store and is asked for
//   by a restore.
// - A write made with a root key is authored by the kind RootKey with the
//   id of the entity. The genesis block is authored by the kind with id 0:
//   it precedes the first root key.
// - A rotation creates a root key and revokes every other one in the same
//   write. Its author is a cluster admin acting in person, or the node of
//   the primary for the command on the host. A root key authors neither.
//   A cluster admin can replace a lost root key.
// - The first root key of a cluster is created by the node of the primary,
//   in a block after the genesis block. The installer prints it.
// - A revoked root key stays, and its wrap is not cleared: the write log
//   holds the wrap in any case. The primary refuses a revoked key wherever
//   it takes one.
// - A cluster from before this entity held its root key as a keyslot (see
//   secret_keyslot.dm). An open moves it into a root key with the same
//   wrap, as a write of the node of the primary.
// - No viewer receives a root key.
//
// Proposed, not built. See Root key in
// docs/future-work/user-signed-mutations-and-two-key-secrets.md.
//
// - A signing public key and a wrap public key in place of the wrap under a
//   derived key: a key that signs and a key that a shared key is wrapped to
//   are different kinds of key.
// - The first root key created in the genesis block, with the first
//   settings and spaces.
// - More than one root key that is not revoked.
// - A request made with a root key signed by it, and a write that adds or
//   revokes a root key authored by a root key.

type RootKey@R35 {
    id@1: u64 [key]
    smk_version@2: PositiveU32
    wrapped_smk@3: NonEmptyBytes
    nonce@4: NonEmptyBytes
    kdf_salt@5: NonEmptyBytes
    revoked_at@6: ?i64
    laws instance {
        revoked_once@1 on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        never_deleted@2 on delete {
            forbid true
        }
        fixed_after_creation@3 on update {
            immutable (smk_version, wrapped_smk, nonce, kdf_salt)
        }
    }
    laws entity {
        one_stays_unrevoked@4 [scan = true] {
            assert revoked_at is absent || (any k in RootKey where k.id != id : k.revoked_at is absent)
        }
    }
}
