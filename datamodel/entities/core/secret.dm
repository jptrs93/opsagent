/// A secret with no space is a system secret. Administrators can use system
/// credentials in cluster settings. The platform manages system
/// secrets whose key begins with "internal.". In a space the same prefix
/// has no special meaning.
///
/// The primary holds the cluster CA, its own certificate and key, and the
/// workload CA. An issued ACME attempt pins the exact version of its
/// internal certificate secret. Only nodes publishing that hostname receive
/// the certificate and key.
type Secret@R4 {
    id@1: u64 [key]
    key@2: FileName
    /// absent: a system secret
    space_id@3: ?Space.id
    /// Every stored version has a seal. Write requests and viewer records
    /// omit it.
    sealed@4: ?oneof {
        type PrimarySealed {
            master_key_version@1: PositiveU32
            /// The primary encrypts the credential directly with its master key.
            ciphertext@2: NonEmptyBytes
            nonce@3: NonEmptyBytes
        }@1
        type CustodialSealed {
            /// The writer wraps the data encryption key (DEK) using this public key.
            key_id@1: CustodialKey.id
            /// The value encrypted with the DEK, including its nonce and tag.
            encrypted_value@2: NonEmptyBytes
            /// SHA-256 of the canonical DataKeyWrap, including the writer's proof.
            wrap_hash@3: [32]u8
            /// The keeper encrypts that same DataKeyWrap with its own key.
            sealed_dek_wrap@4: type KeeperSeal {
                keeper_key_version@1: PositiveU32
                ciphertext@2: NonEmptyBytes
                nonce@3: NonEmptyBytes
            }
        }@2
    } [redact]
    /// Only primary credentials carry plaintext on the wire. A space write
    /// supplies separate encrypted parts. Viewer records omit all content.
    value@5: ?NonEmptyBytes [redact]
    directory_id@6: ?VaultDirectory.id
    laws value {
        system_secret_has_no_directory@1 {
            forbid space_id is absent && directory_id is present
        }
    }
    laws instance {
        fixed_after_creation@2 on update {
            immutable (space_id)
        }
    }
    laws entity {
        /// An absent space_id and an absent directory are values of the key: two
        /// system secrets, or two secrets at the top of a space, do not share
        /// a name.
        secret_sibling_key@3 {
            unique (space_id, directory_id, key)
        }
    }
    laws global {
        directory_in_space@4 {
            assert directory_id is absent || directory_id->space_id == space_id
        }
        delete_needs_unused@5 on delete {
            prose "A Secret cannot be deleted while a Deployment version in use or a current Ingress pins it, the SystemConfig names it, or an AcmeIssuanceAttempt names it as its certificate."
        }
        protection@6 {
            prose "A stored space secret uses CustodialSealed for its space. An issued ingress private key uses CustodialSealed for the system scope. Other system secrets use PrimarySealed."
        }
        key_epoch@7 {
            prose "For each new custodial value the writer generates a fresh DEK and wraps it using the highest epoch for the secret's space_id. That epoch must be Established. A Pending epoch blocks new values even if an earlier key is available. A rename or directory change that retains the value preserves the entire seal, including key_id, even after rotation."
        }
    }
    laws access {
        permissions@1 {
            prose "For secrets in a space, viewing requires secret.view, creation requires secret.write, updating requires secret.view and secret.write, and deletion requires secret.view and secret.delete."
        }
        internal_access@2 {
            prose "The primary manages internal secrets. An ACME initiator may write only the certificate secret of its own attempt. No session or link may create, change, reveal or delete one. SystemConfig, Deployment and Ingress may never pin one."
        }
        system@3 {
            prose "Viewing the metadata of any system secret requires cluster.view. Creating an administrator-managed system secret requires cluster.configure. Updating or deleting it requires cluster.view and cluster.configure. Only SystemConfig may pin it. No Deployment or Ingress may pin a system secret."
        }
    }
}
