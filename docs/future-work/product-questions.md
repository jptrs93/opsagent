# Product questions

These are candidates for review. Track known implementation limits in
[Rust gaps](rust-primary-remaining-work.md).

- Should an asset upload offer to update pinned deployments? Show which
  workloads would change and which versions remain in use.
- What should an operator see about deployments in a space, node hardware
  and interfaces, and why a pending instance cannot be placed?
- Show log and metric storage by node, including active data and archives.
  Distinguish measured local usage from estimated bucket usage.
- Consider repository-level build cache controls, checking that a flake
  target exists at a selected commit and preserving editor usability with
  many open deployments.
- Review [future work on single sign-on](user-invite-links.md#future-work-on-single-sign-on),
  how provider deactivation affects live sessions and whether a
  password-protected key should require a second factor.
- Test certificate renewal on multiple publishers and decide how to
  expose retries and the retention of unused certificates.
- Investigate stale connections across a published port change. Exercise
  long-lived UDP and TCP flows and verify unrelated connections survive.

See the [open work index](../README.md#open-work) for design proposals.
