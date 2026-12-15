/// A secret is in a space, or it is a system secret: one with no space, held
/// for the cluster. A system secret is of one of two kinds.
///
/// - An internal secret has a key that starts with internal. and is written
/// by the primary or by a node. No session writes, reveals or deletes one
/// and nothing pins one. Each says who receives it: the cluster CA, the
/// certificate and key of the primary and the workload CA stay with the
/// primary, and the certificate of an ACME hostname goes to the nodes that
/// publish the hostname.
/// - Any other system secret is the cluster admin's: a credential that the
/// settings of the cluster pin, such as the key of the backup bucket, the
/// GitHub token or the TLS bundle of the web listener.
type Secret@R4 {
    id@1: u64 [key]
    fs@2: type SecretFs@C29 {
        key@1: FileName
        directory_id@2: ?VaultDirectory.id
    }
    /// absent: a system secret
    space_id@3: ?Space.id
    sealed@4: ?type SealedSecret {
        smk_version@1: PositiveU32
        ciphertext@2: NonEmptyBytes
        nonce@3: NonEmptyBytes
    }
    /// Built on 2026-12-06 as an intermediate state, until a secret is
    /// wrapped by its writer: the value a write states. The primary seals it
    /// into sealed before the write is logged, so no stored secret and no
    /// event holds it. A write of the group of secret values states it,
    /// and so does the write of the certificate of an ACME attempt. A write
    /// of the group of secret placement states neither value nor sealed,
    /// and the primary gives it the sealed value the state holds.
    value@5: ?NonEmptyBytes
    laws value {
        system_secret_has_no_directory@5 {
            forbid space_id is absent && fs.directory_id is present
        }
    }
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        reserve @6
        /// An absent space_id and an absent directory are values of the key: two
        /// system secrets, or two secrets at the top of a space, do not share
        /// a name.
        secret_sibling_key@2 {
            unique (space_id, fs.directory_id, fs.key)
        }
    }
    laws global {
        directory_in_space@3 {
            assert fs.directory_id is absent || fs.directory_id->space_id == space_id
        }
        delete_needs_unused@4 on delete {
            prose "A Secret cannot be deleted while a Deployment version in use pins it, the SystemConfig names it, or an AcmeIssuanceAttempt names it as its certificate."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a Secret requires secret.view. Creating one requires secret.write. Updating one requires secret.view and secret.write. Deleting one requires secret.view and secret.delete."
        }
        internal@2 {
            prose "An internal secret is a system secret whose key starts with internal. No session and no link writes, reveals or deletes one, and nothing pins one."
        }
        system@3 {
            prose "A system secret is under the permissions of the cluster in place of those of a secret. Viewing one requires cluster.view. Creating one that is not internal requires cluster.configure. Updating or deleting one that is not internal requires cluster.view and cluster.configure. The SystemConfig alone pins one, and no Deployment does."
        }
    }
}
