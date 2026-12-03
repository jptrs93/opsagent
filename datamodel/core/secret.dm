type Secret@4 root {
    id@1: u64 [key]
    fs@2: type SecretFs {
        key@1: string [max_length = 255, min_length = 1]
        directory_id@2: ?VaultDirectory.id
        laws {
            file_name {
                forbid key in [".", ".."]
                forbid key.contains("/") || key.contains("\\") || key.contains("\u0000")
            }
        }
    }
    space_id@3: Space.id [mutable = false]
    sealed@4: ?type SealedSecret {
        smk_version@1: u32 [min = 1]
        ciphertext@2: bytes [min_length = 1]
        nonce@3: bytes [min_length = 1]
    }
    laws {
        directory_in_space {
            assert fs.directory_id is absent || fs.directory_id->space_id == space_id
        }
        secret_sibling_key {
            unique (space_id, fs.directory_id, fs.key)
        }
    }
}
