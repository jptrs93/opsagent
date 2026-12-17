# Node software and profiles

See the [node reference](../../user-docs/src/routes/reference/node/+page.svelte),
[release and status contract](../../datamodel/entities/core/node.dm),
[profile laws](../../datamodel/entities/core/node_profile.dm) and
[worker](../../rust/crates/worker/README.md) for the current design.

## Upgrade and reporting questions

- A change of the release or the proxy release requires `node.upgrade` in addition to the node
  update permission. How should the machine restore a working agent
  and reconciler if the new pair cannot start?
- Distinguish an upgrade in progress from a node that stopped reporting.
  How long should the UI wait, and what status should an evicted node show?
- Exercise concurrent fact reports and operator edits. Bound report volume
  when the proxy alternates between failure and recovery in a crash loop.

## Profile questions

- How can an operator check that at least one listed key actually works
  before a restrictive profile takes effect? Consider a way back in after
  an accidental lockout.
- Distinguish a missing local account from an account provided by LDAP
  or SSSD. Decide whether creating accounts, selecting a shell and setting
  privileges should be a separate feature.
- [Changing a profile](../../datamodel/entities/core/node.dm) requires `node.update` and `cluster.configure`.
  How should a re-enrolled machine report files left by an earlier profile?
