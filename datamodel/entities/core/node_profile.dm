/// A node profile is the configuration of the machine that a node applies
/// when the node references the profile. A node may instead state the same
/// sections inline (Node, InlineNodeProfile).
///
/// - A node references a profile by id and version. A write that updates a
/// profile also updates every node that references it to the new version,
/// in the same block (Node, profile_reference_current). See docs/engineering/engine.md,
/// Node profiles.
///
/// - A profile is in no space. A cluster admin writes it.
/// - A section that is absent is not managed: the node leaves that part of
/// the machine as it is. A section that is present is owned whole by the
/// node.
/// - ssh is the OpenSSH server: whether it accepts passwords, and the keys
/// the accounts of the machine accept. The profile creates no account.
/// - sudo is the accounts that run any command with sudo without a password.
type NodeProfile@R30 {
    id@1: u64 [key]
    name@2: Label [redact]
    ssh@3: ?type SshServer@C38 {
        password_authentication@1: bool
        /// Added: the keys of the profile are accepted beside the keys in
        /// the account's own ~/.ssh/authorized_keys. Exact: the keys of the
        /// profile are the only keys sshd accepts, and an account the
        /// profile does not list accepts none.
        mode@2: enum SshKeysMode { Added@1 | Exact@2 }
        /// a group of keys and the accounts that accept them; an account
        /// that several groups list accepts the keys of each
        access@3: []type SshAccess@C39 {
            /// the names of accounts of the machine. Up to v0.0.647 this was
            /// one name, user: a list of one name is the same bytes.
            users@1: []NonEmptyString
            authorized_keys@2: []type AuthorizedKey {
                /// an OpenSSH public key line: the type and the key
                key@1: NonEmptyString
                comment@2: string
            }
            laws value {
                user_is_an_account_name@1 {
                    prose "Each user is a POSIX account name: a lowercase letter or an underscore, then lowercase letters, digits, underscores or hyphens, at most 32 in all."
                }
                keys_unique@2 {
                    prose "No key is listed twice, the comment left out."
                }
                has_a_key@3 {
                    forbid authorized_keys == []
                }
                keys_one_line@4 {
                    prose "No key and no comment holds a line break or another control character."
                }
                has_a_user@5 {
                    forbid users == []
                }
                users_unique@6 {
                    prose "No user is listed twice."
                }
            }
        }
        laws value {
            exact_needs_a_way_in@1 {
                forbid mode == Exact && !password_authentication && access == []
            }
        }
    } [redact]
    sudo@4: ?type Sudo@C41 {
        /// the accounts that run any command with sudo without a password
        passwordless_users@1: []NonEmptyString
        laws value {
            user_is_an_account_name@1 {
                prose "Each user is a POSIX account name."
            }
            users_unique@2 {
                prose "No user is listed twice."
            }
        }
    } [redact]
    laws entity {
        node_profile_name@1 {
            unique (name)
        }
    }
    laws global {
        delete_needs_unused@2 on delete {
            prose "A NodeProfile cannot be deleted while a Node has it."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a NodeProfile requires cluster.view. Creating one requires cluster.configure. Updating or deleting one requires both."
        }
    }
}
