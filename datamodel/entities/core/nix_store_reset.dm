type NixStoreReset@R20 {
    id@1: u64 [key]
    repo@2: string
    laws value {
        repo_not_empty@1 {
            assert repo.len() >= 1
        }
        repo_max_length@2 {
            assert repo.len() <= 512
        }
    }
    laws instance {
        never_deleted@3 on delete {
            forbid true
        }
        fixed_after_creation@4 on update {
            immutable (repo)
        }
    }
    laws entity {
        nix_store_reset_repo@5 {
            unique (repo)
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a NixStoreReset requires cluster.view. Only the ResetNixStore operation creates one, and it requires cluster.configure."
        }
    }
}
