// A node profile is the configuration of the machine that a node applies
// when the node references the profile. See docs/engineering/engine.md,
// Node profiles.
//
// - A profile is in no space. A cluster admin writes it.
// - A section that is absent is not managed: the node leaves that part of
//   the machine as it is. A section that is present is owned whole by the
//   node.
// - ssh is the OpenSSH server: whether it accepts passwords, and the keys
//   each account of the machine accepts. The profile creates no account.
type NodeProfile@R31 {
    id@1: u64 [key]
    name@2: Label
    ssh@3: ?type SshServer@C57 {
        password_authentication@1: bool
        // Added: the keys of the profile are accepted beside the keys in
        // the account's own ~/.ssh/authorized_keys. Exact: the keys of the
        // profile are the only keys sshd accepts, and an account the
        // profile does not list accepts none.
        mode@2: enum SshKeysMode {
            Added@1
            Exact@2
        }
        accounts@3: []type SshAccount@C58 {
            // the name of an account of the machine
            user@1: NonEmptyString
            authorized_keys@2: []type AuthorizedKey {
                // an OpenSSH public key line: the type and the key
                key@1: NonEmptyString
                comment@2: string
            }
            laws value {
                user_is_an_account_name@1 {
                    prose "user is a POSIX account name: a lowercase letter or an underscore, then lowercase letters, digits, underscores or hyphens, at most 32 in all"
                }
                keys_unique@2 {
                    prose "no key is listed twice, the comment left out"
                }
                has_a_key@3 {
                    forbid authorized_keys == []
                }
                keys_one_line@4 {
                    prose "no key and no comment holds a line break or another control character"
                }
            }
        }
        laws value {
            accounts_unique@1 {
                prose "no account is listed twice"
            }
            exact_needs_a_way_in@2 {
                forbid mode == Exact && !password_authentication && accounts == []
            }
        }
    }
    laws entity {
        node_profile_name@1 {
            unique (name)
        }
    }
}
