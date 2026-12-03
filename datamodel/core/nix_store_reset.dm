type NixStoreReset@20 root {
    id@1: u64 [key]
    repo@2: string [max_length = 512, min_length = 1, mutable = false]
    laws {
        nix_store_reset_repo {
            unique (repo)
        }
        never_deleted on delete {
            forbid true
        }
    }
}
