/// One wrapping of the secrets master key under the machine key of a node.
///
/// - FormerRootKey is the root key of a cluster from before the RootKey
/// entity (see root_key.dm): the master key wrapped under the Argon2id key
/// derived from the root key. No write creates one. An open moves it into
/// a RootKey and deletes the keyslot, and the write log of such a cluster
/// still holds it.
/// - No viewer receives a keyslot.
type SecretKeyslot@R21 {
    id@1: u64 [key]
    smk_version@2: PositiveU32
    wrapped_smk@3: NonEmptyBytes
    nonce@4: NonEmptyBytes
    wrapping@5: oneof {
        type MachineKey@C30 {
            node_id@1: Node.id
        }@1
        type FormerRootKey {
            kdf_salt@1: NonEmptyBytes
        }@2
    }
    laws instance {
        reserve @1
    }
}
