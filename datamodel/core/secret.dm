type Secret@R4 {
    id@1: u64 [key]
    fs@2: type SecretFs@C29 {
        key@1: FileName
        directory_id@2: ?VaultDirectory.id
    }
    space_id@3: Space.id
    sealed@4: ?type SealedSecret {
        smk_version@1: PositiveU32
        ciphertext@2: NonEmptyBytes
        nonce@3: NonEmptyBytes
    }
    // Built on 2026-12-06 as an intermediate state, until a secret is
    // wrapped by its writer: the value a write states. The primary seals it
    // into sealed before the write is logged, so no stored secret and no
    // event holds it. A write of the group of secret values states it,
    // and so does the write of the certificate of an ACME attempt. A write
    // of the group of secret placement states neither value nor sealed,
    // and the primary gives it the sealed value the state holds.
    value@5: ?NonEmptyBytes
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        secret_sibling_key@2 {
            unique (space_id, fs.directory_id, fs.key)
        }
    }
    laws global {
        directory_in_space@3 {
            assert fs.directory_id is absent || fs.directory_id->space_id == space_id
        }
    }
}
