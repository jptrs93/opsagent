/// One record per repository. Its entity version is the desired generation.
/// Each accepted reset advances the version even when the body is unchanged.
/// A worker that reconnects can reconcile directly to the latest generation.
type NixStoreGeneration@R19 {
    id@1: u64 [key]
    repo@2: NonEmptyString
    laws value {
        repo_max_length@1 {
            assert repo.len() <= 512
        }
    }
    laws instance {
        never_deleted@2 on delete {
            forbid true
        }
        fixed_after_creation@3 on update {
            immutable (repo)
        }
    }
    laws entity {
        nix_store_generation_repo@4 {
            unique (repo)
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a NixStoreGeneration requires cluster.view. Only ResetNixStore creates or advances a generation. It requires cluster.configure."
        }
    }
}
