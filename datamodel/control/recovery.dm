/// A destination of recovery copies. Its version is the version of its
/// wrapping key: an update replaces the key.
type WrappingRecipient@R1003 {
    id@1: u32 [key]
    wrapping_key@2: WrappingKey
}

type WrappingKey@C6 {
    scheme@1: enum WrappingScheme { HpkeX25519@1 | MlKem768X25519@2 }
    public_key@2: bytes
    laws value {
        key_length@1 {
            assert scheme == HpkeX25519 && public_key.len() == 32 || scheme == MlKem768X25519 && public_key.len() == 1216
        }
    }
}

/// The recipient of the recovery copies of custodial keys and the
/// recipient of those of guard keys.
type RecoveryPolicy@R1010 [singleton] {
    custody@1: WrappingRecipient.id
    guard@2: WrappingRecipient.id
}
