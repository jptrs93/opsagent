// Proposed. Not built as an entity. From the discussion of 2026-12-01. See
// Root key in docs/future-work/user-signed-mutations-and-two-key-secrets.md.
//
// Since 2026-12-03 the code has a root key without this entity: the code of
// the RecoveryCode keyslot (see secret_keyslot.dm). The master password and
// the root session are gone. The primary checks the key by opening the
// keyslot, and a write made with it is authored by the kind RootKey with no
// id. It creates a cluster admin and recovers one, and nothing else.
//
// The key at the root of the authority of a cluster. It takes the place of
// the master password and of the recovery code.
//
// - The root has no tag while it is a proposal. It takes the next free root
//   tag of core when it is built.
// - The first root key is created in the genesis block of a cluster, with
//   the first settings and spaces. The installer prints it.
// - A cluster may hold more than one root key.
// - A write that adds or revokes a root key is authored by a root key.
// - The write that adds a root key carries a wrap of every shared key to the
//   new key. The caller makes the wraps before the write.
// - A revoked root key stays, because older writes are checked against it.
// - A request made with a root key is signed by it. There is no session for
//   a root key.
//
// Open:
// - One public key or two. The sketch of the discussion has one. Two are
//   written here, because a key that signs and a key that a shared key is
//   wrapped to are different kinds of key.
// - Who replaces a root key that is lost.
// - Which stream holds a root key. A worker checks a control entry against
//   it.

type RootKey@R {
    id@1: u64 [key]
    created_time@2: i64
    signing_public_key@3: NonEmptyBytes
    wrap_public_key@4: NonEmptyBytes
    revoked_time@5: ?i64
    laws instance {
        revoked_once@1 on update {
            assert before.revoked_time is absent || before.revoked_time == after.revoked_time
        }
        never_deleted@2 on delete {
            forbid true
        }
        fixed_after_creation@3 on update {
            immutable (created_time, signing_public_key, wrap_public_key)
        }
    }
    laws entity {
        one_stays_unrevoked@4 [scan = true] {
            assert revoked_time is absent || (any k in RootKey where k.id != id : k.revoked_time is absent)
        }
    }
}
