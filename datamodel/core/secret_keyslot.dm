type SecretKeyslot@R21 {
    id@1: u64 [key]
    smk_version@2: PositiveU32
    wrapped_smk@3: NonEmptyBytes
    nonce@4: NonEmptyBytes
    wrapping@5: type MachineKey@C30 {
        node_id@1: Node.id
    }@1 | type RecoveryCode {
        kdf_salt@1: NonEmptyBytes
    }@2
    laws instance {
        recovery_slot_kept@1 on delete {
            forbid before.wrapping is RecoveryCode
        }
    }
}
