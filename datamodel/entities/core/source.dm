/// One origin per source. Its owner controls publication and the
/// credential used to fetch from it. Deployments pin a definition.
/// Availability and credential selection follow the current version.
type Source@R61 {
    id@1: u64 [key]
    name@2: Label
    space_id@3: ?Space.id
    available_to@4: []Space.id
    origin@5: oneof {
        type SourceRepository {
            repo@1: NonEmptyString
        }@1
        type SourceImage {
            image@1: NonEmptyString
        }@2
    }
    verification@6: oneof {
        type PinnedInput {
        }@1
        type SignedInput@C80 {
            /// Ed25519 public keys accepted for this origin.
            signing_keys@1: [][32]u8
            laws value {
                keys_required@1 {
                    assert signing_keys.len() >= 1
                }
            }
        }@2
    }
    credential@7: ?SecretRef
    laws value {
        availability@1 {
            prose "A local source has an empty available_to and serves only its owning space. A cluster source serves exactly the distinct spaces in available_to. An empty list shares it with none."
        }
    }
    laws instance {
        scope_fixed@2 on update {
            immutable (space_id, origin)
        }
    }
    laws entity {
        source_name@3 {
            unique (space_id, name)
        }
    }
    laws global {
        credential_scope@4 {
            prose "A local source pins a secret of its own space. A cluster source pins only a system secret with purpose SourceCredential dedicated to this origin."
        }
        dedicated_credential@6 {
            prose "Two cluster sources pinning the same credential secret must have the same origin. A credential may be rotated without changing a deployment pin."
        }
        deletion@5 on delete {
            prose "No live deployment or active assignment pins this source and no grant or template names it."
        }
    }
    laws access {
        administration@1 {
            prose "Use cluster_source for a cluster source and space_source in the owning space otherwise. Creation requires manage. Update and delete require view and manage. A consumer with source.use in a space served by this source can also view the definition."
        }
        credential_access@2 on change {
            prose "Attaching a credential requires secret.reveal in the owning space or cluster.configure for a system credential. No source permission conveys secret.reveal."
        }
    }
}

type SourceRef@C81 {
    source_id@1: Source.id
    version@2: PositiveU32
    laws global {
        version_exists@1 {
            prose "The referenced version is a retained source definition."
        }
    }
}
