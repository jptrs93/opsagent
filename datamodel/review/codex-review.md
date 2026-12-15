# Law review and recommendations

15 December 2026 · Codex · Working tree based on `ffbad57c`

[Open questions](http://127.0.0.1:8765/) · [Proposed changes](http://127.0.0.1:8765/?codex=changes) · [All second opinions](http://127.0.0.1:8765/?codex) · [Run the deck](README.md)

**Keep the five law levels and the specialist operation paths.** The biggest
opportunity to simplify the product is to be more selective about which
relationships must stay true forever. A running instance needs its exact
deployment version. A revoked invitation has no continuing need for the
deployment it once suggested granting access to. Today both relationships
affect what the engine can delete.

**My order of work** would be to fix listener admission and built-in creation
first, agree on the authority to move secrets and change workloads next,
then remove the unnecessary lifetime dependencies. The [50 cards proposing
changes](http://127.0.0.1:8765/?codex=changes) include several groups that
can be settled together.

## 1. Let historical records stop controlling live objects

**An invite can outlive the authority it conveys.** I created an invitation
suggesting a grant on a stopped deployment, revoked the link, committed, and
tried to delete the deployment. The engine returned `Referenced`. In the
control case I left the suggested grant off the invite. Deletion succeeded.

The [invite](../entities/core/user_invite.dm) promises that its suggestions
give no rights. Yet the [reference index](../../rust/crates/engine/src/references.rs)
treats those suggestions as live dependencies, and
[template changes](../../rust/crates/engine/src/permissions/grants.rs) also
revalidate referring invites. Revocation preserves the suggestions and
the invite cannot be deleted.

I would remove saved suggestions unless they earn their place in the approval
workflow. If they stay, store them as suggestions that can go stale. Resolve
them when preparing approval, show any missing targets and validate only the
grants the approver actually submits. Keep the invite ID, authorship and use
count for history. This removes a permanent dependency and a reason to revisit
old invitations on template changes.

**Give each projection its actual lifetime.** I disagree with the deck's
suggestion that one answer covers all nine projection references. The
[viewer schema](../projections/viewer_core.dm) already explains the desired
deletion behavior. The [node producer](../../rust/crates/projection/src/node/topology.rs)
and [viewer producer](../../rust/crates/projection/src/render.rs) show why it
takes several rules.

| Output | What should keep it present |
| --- | --- |
| Live volume list | A live deployment. Keep the existing live reference here. |
| Assignment | A non-final, assigned instance that the node needs to run or stop. Supply its exact pinned configuration. Pending instances have no assignment. |
| Viewer deployment | A live deployment or an instance still using a retained version. Preserve the deletion marker until the last such instance finishes. |
| Route, ingress peer or DNS entry | The placement or publication it represents. Only serving ordinals are advertised. An instance can still need cleanup after it stops serving. |
| Reported groups and enclosing space paths | A remaining visible child. Derive historical path IDs from pinned versions and remove empty groups. |

Use a live reference where the target must exist. Use a historical ID or
versioned reference where a consumer needs an earlier fact. Give that
reference an explicit end condition. Keep applying today's viewing rights to
retained records. In particular, reusing a name must never transfer access
to an older deployment.

## 2. Review what each permission lets its holder cause

The [access glossary](../entities/core/authz.dm) is a real improvement.
Typed rule variants, explicit permission lists, the distinction between a
create in a space and an edit of an exact ID, and the separation of viewing
from revealing a secret all help. Keep `laws access` and its independent
numbering. A second policy language would duplicate the vocabulary.

I would **reopen three personally approved cards**. These are design
recommendations from reading the authorization and projection code. The
saved approvals are unchanged.

| Decision | Why reopen it | My preference |
| --- | --- | --- |
| [Grant writes](http://127.0.0.1:8765/?codex=entities/core.access.AuthzGrant@R13.A1) | A cluster admin is a human acting in person with `access.write`. The [grant and template writers](../../rust/crates/engine/src/permissions/writes.rs) ask for the permission alone. A custom grant can give it to an agent or a service account. | Require a human cluster admin to change grants and templates. Keep the existing view requirement on grant updates and deletes. If administering grants through automation is a product feature, explicitly describe it as full authority to delegate. |
| [Deployment pins](http://127.0.0.1:8765/?codex=entities/core.access.Deployment@R1.A4) | An image change can change the consumer of an unchanged secret. The [pin comparison](../../rust/crates/engine/src/permissions/writes.rs) also ignores versions, so selecting a different version of the same secret is exempt. | Require `secret.use` for each secret delivered to the proposed workload. Permit removing a pin. Count a new version of an asset or plain value as a new input. A grant change on its own need not stop an existing workload. |
| [Node visibility](http://127.0.0.1:8765/?codex=entities/core.access.Node@R3.A1) | An applicable allow for logs alone can expose a space, then every eligible node and its reports. A deny of the action does not necessarily hide the space. | Keep the space name for navigation. Supply a small placement summary where needed. Reserve the full node and diagnostic records for `node.view`. |

Four related cases deserve explicit decisions.

- **Moving a secret changes its audience.** Source metadata and delete
  permissions plus destination write permission are insufficient when the
  author can reveal the value only at the destination. I would require
  source `secret.reveal` for that transfer. Keep ordinary renames free of
  this requirement. [Rust already excludes space 0 from both ends](../../rust/crates/engine/src/submission/moves.rs).
- **A mount gives access to data.** A deployment in the default space can be
  a useful address target. Making its volume available on the same basis
  also allows another workload to read or modify data. I would start with
  same-space mounts and explicit authority over the source deployment.
  Introduce cross-space volume sharing only for an identified use case.
- **A move can change policy meaning.** The [protocol introduction](../protocols/client/writes.dm)
  still requires a human cluster admin. The numbered laws and Rust use
  source and destination rights. Keep the latter for ordinary moves. A
  rewritten network endpoint can change which spaces a rule connects even
  when only the ID changes. Require policy management for that case or
  refuse the move until the policy is edited separately.
- **Repository checks spend the cluster's authority.** An upload supplies
  the caller's own bytes, so checking for asset write access somewhere is
  reasonable before the destination is known. A repository check can list
  private branches and versions. Define which sources the cluster makes
  available to deployers and use the same rule for validation and builds.
  If all deployers share the whole catalogue, say that explicitly.

## 3. Fix ambiguous inputs before creating more laws

I repeated the [31 earlier probes](../../docs/future-work/rust-primary-law-probes.md)
against this working tree in a temporary copy. **22 of the 24 previously
accepted violations are now rejected.** The two remaining accepts are an
empty executable and a stopped image change that keeps the version. All
six original controls behaved as before. The separate case that creates a
second built-in node policy still committed.

These additional cases went through `Engine::submit` under the test admin
session. I used a fresh test store for each listener case and the existing
move fixture for the other comparisons.

| Observed at admission | What I would specify |
| --- | --- |
| HTTP settings `:not-a-port`, `:65536` and `:0` each committed. So did HTTP `:8080` with HTTPS `0.0.0.0:8080`, and HTTP sharing the cluster address `:9443`. Changing HTTP to `:8081` succeeded as a control. | Parse enabled endpoints once. Use ports 1–65535 for persisted listeners. Compare normalized bindings across HTTP, HTTPS and cluster listeners, including wildcards. Use the same parse for workload reservations. The [primary](../../rust/crates/primary/src/lib.rs) expands `:8080` to `0.0.0.0:8080`. The [validator](../../rust/crates/engine/src/validation.rs) currently compares trimmed strings. |
| A second policy marked `Default` committed. Editing the seeded policy's marker, name or existence was refused. | Only provisioning may assign a built-in marker. Protect creation as well as later changes. Preserve the intentional ability to disable the default placement policy. |
| Both `web_api` and `web-api` committed in the same space. [DNS normalization](../../rust/crates/projection/src/node.rs) maps them to one label. | Keep space-wide name uniqueness. For virtual services, reserve the rendered DNS label or require a canonical service name. Check name reuse during withdrawal of the old service. |
| A policy name of 32 copies of `é` passed and 33 failed. A file name of 127 passed and 128 failed. | E2E string length counts Unicode scalar values. Rust string length counts UTF-8 bytes here. Use characters for display names and an explicit byte budget for filesystem components. |
| A second top-level plain value named `db` failed. | Keep the [Rust sibling key](../../rust/crates/engine/src/laws/files.rs). In the DSL, absent optional values in `unique` do not collide, while two absent values compare equal in cross-kind checks. Give the root its own key. Keep the vault and asset namespaces separate. |

For the command override, reject an empty executable and preserve subsequent
arguments exactly, including an empty string. For a source change, I would
retire the forced empty version. Two images can legitimately use the same
tag. Clear a stale choice in the editor and accept a complete source and
version in one operation. The server can validate the selected format.
Equality of two version strings tells it nothing about intent.

## Which checks earn their cost?

Keep a cross-object law when changing either end can break a promise that
another component relies on. Name the affected objects and when that promise
ends. The number of objects in the prose alone is a poor estimate of cost.

| Keep | Why and when to check |
| --- | --- |
| One serving owner per deployment and ordinal | A small index protects routing during a handover. Check the complete proposal so release and claim can occur together in either order. |
| Credential ID uniqueness | A sign-in must resolve to one account. The [credential index](../../rust/crates/engine/src/laws/access.rs) supports this even though the written law looks like a nested scan. |
| Placement and hostname policy | Policy changes can invalidate existing placements and published routes. Reassess affected current and pinned versions on relevant changes. Start with the [existing traversal](../../rust/crates/engine/src/policies.rs) until a measured workload justifies a narrower index. |
| Resource feasibility | A single reservation larger than the machine can never fit. Check new or changed requests. Let the scheduler deal with current contention through Pending. A later capacity reduction must still allow a stop. |
| Administrative continuity | A grant or template change can remove the last administrator. Check the before and after sets once per relevant proposal. An approved user in recovery still counts. This does not guarantee that someone can sign in. |

**I would simplify these first.**

- [NodePermissionSelector](../entities/core/node_access_policy.dm) has one
  possible permission. Exact lists, exclusions, ordering and a 256-item
  ceiling add no useful choice to a placement policy. Express allow or deny
  for the selected nodes and spaces directly.
- [Deployment identity](../entities/core/deployment.dm) can be the entity law
  `unique (space_id, name)`. The space reference already establishes
  existence. The three-way comparison is unnecessary for this key. By
  contrast, removing the Space binder from the cross-kind vault laws makes
  the current analyzer report a scan. Keep the indexed form there.
- [Template binding types](../entities/core/authz_grant.dm) already require
  every supplied binding to match a declared ID. Drop `every_binding_declared`
  and retain the check that every required argument is supplied once.
  Likewise, an [ACME initiator that must be in the answering list](../entities/core/acme_issuance_attempt.dm)
  already proves the list is nonempty.
- A one-element placement list and a filter mode that is always refused are
  candidates for the next schema revision. A node ID and the supported filter
  form would remove validation branches. Avoid doing a format migration just
  for these cleanups.
- For short-lived sessions, distinguish “the caller cannot delete this”
  from “the engine must keep this live row forever.” State the minimum
  retained fact needed for replay, identity and audit before promising
  indefinite retention.

## How I would write the laws

The best entries have a concrete subject, an exact predicate and a visible
consequence. `delete_needs_stopped` is a good example. It names the saved
desired state, and the adjacent comment answers the natural question about
instances still shutting down. The [user lifecycle introduction](../entities/core/user.dm)
is similarly useful because it explains what locked and rejected mean to
someone trying to sign in.

My main editorial change would be to make **time and authority** explicit.
Use the same reference points throughout the model.

1. **Admission.** Resolve the caller against state immediately before this
   operation, including earlier accepted operations in the open block.
   A grant edited in this operation cannot authorize another mutation in it.
2. **Proposed state.** Check uniqueness and relationships on the complete
   proposal. Describe primary consequences separately. A successful invite
   use consumes exactly one slot in the same block. A rejected write consumes
   none. Monotonicity alone does not express that promise.
3. **Publication.** At each committed head the state stream should show the
   same information as a fresh snapshot, including removal of formerly
   visible data. A continuing subscription does not preserve old grants.
4. **Retention.** Require exact versions for as long as some stated consumer
   needs them. Specify which information may disappear afterwards.

| Current wording or pattern | Suggested formulation |
| --- | --- |
| “The pickup secret of the request.” | “The caller presents the pickup secret returned when this request was created.” Give polling and one-time token issuance separate conditions. |
| “A user, themselves and not their agent” | Define “personal session” once. Then use “Only the owner acting through a personal session may approve the request.” |
| “No entry … is there twice” | Name the scope and equality key. “Within a deployment, each (protocol, host port) pair occurs at most once.” |
| “A write that finds an enabled grant … leaves one” | “If an approved human holds access.write before the operation, at least one approved human must hold it afterwards.” |
| `AssetContent.lifecycle` | Keep the uploading session in access. State first attachment and the asset write as an atomic effect. Give reclamation its own rule over retained versions when it is implemented. |

Use executable predicates where they make the condition easier to check.
I verified the following forms with the E2E checker in an isolated model
copy. The examples are excerpts from different owners.

```text
name_in_space@28 {
    unique (space_id, name)
}

plain_value_root_key@5 where fs.directory_id is absent {
    unique (space_id, fs.key)
}
plain_value_sibling_key@2 where fs.directory_id is present {
    unique (space_id, fs.directory_id, fs.key)
}

pending_states_its_resource@3 {
    assert (pending_resource is present) == (state == Pending)
}
```

Keep prose for access and relationships that need the domain explanation.
A prose law's inferred read set cannot tell us the cost of its implementation.
For consequential prose rules, add one accepted example and a nearby refusal.
Keep release history, temporary implementation gaps and decisions that were
reversed in the review record. Several invite headers still promise link keys
in projected records, while the [renderer](../../rust/crates/projection/src/render.rs)
clears them. A reader should never have to infer the current rule from dates.

## Remaining decisions in the deck

| Topic | Recommendation |
| --- | --- |
| Space management | Keep cluster-wide `space.manage`. Describe space visibility as navigation metadata based on an applicable allow. Separately define visibility of the contents and eligible machines. |
| Snapshot and subscription | Use `cluster.view` for counts, log size and backup health. [Snapshot dispatch](../../rust/crates/runtime/src/dispatch.rs) and [backup updates](../../rust/crates/runtime/src/subscriptions.rs) currently use a human admin check for backup status. Define the audience and clearing behavior of the separate secret-status flags. |
| Logs and archive | Use `cluster.view` for storage health and `view_logs` for actual output. Keep the global commit number available to sessions allowed to read Head. A series filter additionally reveals when that kind changes. I would use the scoped stream for that need. |
| Login and delegation | Resume binds a valid credential to an unbound connection. Logout clears the binding and subscriptions. Revocation invalidates the session. Separate the ten-minute request window from the fifteen-minute pickup window. The [engine](../../rust/crates/engine/src/permissions/account.rs) currently checks the Active owner at issuance, after returning non-approved statuses. |
| Enrolment and node operations | A [signed certificate request](../../rust/crates/application/src/pki.rs) proves possession when made. Allow status and certificate collection for that key and recheck membership at release. Derive the projection and progress report identity from the current member connection. |
| Root authority | Keep rotation with an in-person cluster admin. A separate permission an admin can grant themselves adds little. Recheck the active key set when replacing it. |
| Cluster-issued TLS | Respect the earlier deferral. If it returns, derive names from the service and addresses from the assignment at issuance. A space suffix alone cannot establish ownership of a particular service name. |
| Refusal order | Defer fine ordering of request-only errors until the caller can distinguish them. Keep state-dependent diagnostics behind authorization. Protect built-ins in validation independently. |

## Reading the evidence

The [earlier audit](../../docs/future-work/rust-primary-law-audit.md) is a
snapshot of another revision. Its evidence is useful, especially the
positive controls. Its gap counts no longer describe this checkout. Also
separate approval of a product rule from confirmation of a Rust path. A
question about whether code has been read is a verification task.

The current deck has 598 cards. I reviewed the 121 access laws, 309 other
written laws, 167 implied laws and one open point. The 272 Codex comments
cover every prose law, all 40 open questions and selected additional laws.
Of the 50 proposed changes or removals, 21 are on open cards, 26 are on
cards previously accepted by Claude and three are on personally approved
cards. These are recommendations. No answers or law text changed.

I ran `e2e check datamodel` and the following Rust suites with toolchain
1.100.1. They passed 198 tests. The million-connection test was ignored by
the suite.

```sh
cd rust
cargo test --locked --offline -p engine -p projection -p runtime --lib --tests
```

To repeat the original cases, use the [probe instructions](../../docs/future-work/rust-primary-law-probes.md#reproduce)
with a copy of the working tree in place of the archived revision. For the
invite comparison, seed a stopped deployment with ID 2 in space 1 using
[the move fixture](../../rust/crates/engine/src/integration/moves.rs).
Create a user invite with an exact deployment view rule for ID 2, revoke
through `ViewedUpdates`, commit, then submit the deployment deletion. Repeat
with an empty `grants` list. Neither case requires a user to accept the invite.

The probe runs used an isolated copy, local test data and the test log.
They establish engine behavior for the cases described. I did not bind
the proposed endpoints, operate a live cluster, exercise DNS resolution on
a worker, or independently verify every transport path. The permission
recommendations are based on the stated contract and selected code paths.
