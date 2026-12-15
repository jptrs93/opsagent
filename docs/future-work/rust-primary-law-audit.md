# Rust primary law audit

14 December 2026 · Working tree based on `bfc37508c747` · [Full register](rust-primary-law-register.md) · [Reproduction and case results](rust-primary-law-probes.md)

**Keep the two validation passes. Close the admission gaps first.** The engine already handles
several difficult cases correctly, including moving claims within one operation, checking old
deployments when policy changes, and preserving the last administrator grant. It also commits
a host mount of `/`, a listener on a nonexistent node, invalid cluster settings and changes to
a protected built-in policy. All four came through ordinary authenticated writes under an
administrator session.

**Put access decisions in the spec under a separate `policy` declaration.** Keep the rules for
valid stored data, including the contents of grants, as laws. Bind policies to operations and
reads. That makes it possible to review what a user may do independently of what any writer
may store.

## Scope and evidence

The [register](rust-primary-law-register.md) links each identity to its declaration, relevant
Rust paths and a recommendation. The count is by law identity. One missing validator can
explain many rows.

| Evidence on the reviewed paths | Numbered | Implied | Total |
|---|---:|---:|---:|
| Explicit check or index | 173 | 54 | 227 |
| Maintained by the permitted writers or producers | 54 | 93 | 147 |
| Only partly covered or scope unclear | 8 | 9 | 17 |
| No matching enforcement found | 63 | 1 | 64 |
| Specification and implementation disagree | 5 | 2 | 7 |
| Future or outside the primary | 2 | 6 | 8 |
| **Total** | **305** | **165** | **470** |

Half of the 64 gaps sit in
[deployments and nested values](rust-primary-law-register.md#deployments-and-their-nested-values).
Another 17 concern
[scalars and settings](rust-primary-law-register.md#root-keys-scalars-and-settings), 14
concern
[network policies, nodes and profiles](rust-primary-law-register.md#instances-network-policy-nodes-and-node-profiles),
and one concerns a
[missing listener reference](rust-primary-law-register.md#implied-references-of-stored-entities).

The local E2E tools passed `e2e check datamodel` across 78 files in nine modules.
`e2e laws datamodel` reported 165 ordinary clauses, 90 prose laws, 25 uniqueness rules and 25
immutability rules. It also reported two key laws for each of 37 roots, 88 existence laws and
three transition graphs.
[Some union references are missing from this inventory](#what-the-law-list-misses). The audit
covers all reported identities, including blocks, projections and output contracts. The counts
exclude free-standing comments and the operation and access error catalogues.

I ran the Rust tests and probes in an isolated copy of the working tree, including local
hosting changes. **207 existing tests passed.** The suite skips the million-connection test by
default. The [31 additional cases](rust-primary-law-probes.md) used a fresh database per case
and the real `Engine::submit` permission and validation paths. **24 cases committed contrary
to existing laws.** Another committed a second built-in policy, where the creation rule needs
spelling out. Six controls behaved as intended. I reproduced the same 31 results on the clean
base commit. These are engine results with an administrator session and a test log. They do
not measure network reachability, worker behaviour or production durability. The remaining
findings are source review, with correspondingly less certainty.

## What I would fix first

| Priority | Evidence | Change |
|---|---|---|
| 1. Deployment mounts and host access | An administrator could mount the host root read-only at `/data`. A relative default container path also committed. [HostPath and ContainerPath](../../datamodel/entities/core/scalars.dm#L151), [protected paths](../../datamodel/entities/core/deployment.dm#L302) | Validate the paths and allowed permission for each mount kind. Define protected roots and reject equal paths, ancestors and descendants by path component. `UseHostMounts` grants authority to request a mount. Every permitted mount still has to satisfy these laws. |
| 2. Listeners and cluster availability | Disabling both web listeners, using an invalid address, using identical enabled addresses and pinning `"perhaps"` as a Boolean all committed. A deployment could claim the cluster port. Changing the cluster port to one already claimed also worked. [Settings](../../datamodel/entities/core/system_config.dm#L52), [G2.4](../../datamodel/entities/core/deployment.dm#L388) | Resolve **the pinned versions** in the proposal. Validate the effective settings. Check overlap on the relevant node for both directions of change. Define wildcard hosts, address families, transport and default ports. Include cluster versus web overlap. Whether the OS can actually bind the address is a separate host check. |
| 3. Node policy and profile integrity | Three separate writes renamed, deleted and removed the marker from the seeded default policy. A profile with exact SSH keys, passwords off and no access groups committed. [R23.3–5](../../datamodel/entities/core/node_access_policy.dm#L66), [C57.2](../../datamodel/entities/core/node_profile.dm#L59) | Protect built-in identity and contents on update and delete. Keep the deliberate `disabled` toggle, subject to placement checks. Reserve creation for provisioning. Validate SSH and sudo groups, account names and key entries before accepting a profile. An admissible profile can only guarantee a structurally usable binding. The node knows which accounts exist. |
| 4. Deployment networking | Nonexistent listener node 99 on placement 1, host networking with either ingress or forwarding, passthrough on 80, a relative HTTPS prefix, host port zero and an inverted policy range all committed. [Deployment networking](../../datamodel/entities/core/deployment.dm#L191), [PortRange](../../datamodel/entities/core/network_policy.dm#L23) | Check each listener against the resolved placement. Enforce mode, port bounds on all uses, reserved ports, address forms, filters and canonical paths before indexing claims. Preserve the existing uniqueness and reverse checks. |
| 5. Workload shape and updates | Empty image, empty executable, a one-character Nix revision, zero file descriptor limit and a stopped image changing repository while retaining its version all committed. [Workload](../../datamodel/entities/core/deployment.dm#L7), [R1.10](../../datamodel/entities/core/deployment.dm#L315) | Validate the actual variant supplied. Check source and version together. Complete resource, readiness, environment and issued-certificate checks. Clarify the command and version rules below before implementing them literally. |

The [primary bootstrap](../../rust/crates/primary/src/genesis.rs#L177) supplies an HTTP
fallback if HTTPS is absent. The
[settings validator](../../rust/crates/engine/src/validation.rs#L540) checks reference
existence and pin availability. It never interprets the referenced Boolean there. The
[managed runtime](../../rust/crates/runtime/src/dispatch.rs#L319) separately
[freezes host-owned sections](../../rust/crates/runtime/src/settings.rs#L6). That limits some
requests on managed hosts. Self-hosted tenants and other writers still need the state laws.

### Where those checks belong

1. At [operation dispatch](../../rust/crates/engine/src/submission.rs#L27), validate the
   request shape and authorize against state immediately before this operation, including
   earlier accepted writes in the block. An operation cannot give itself authority by adding a
   grant to its own request.
2. In [the first pass](../../rust/crates/engine/src/validation.rs#L15), call small validators
   from the relevant entity path for fields, nested types, predecessor comparisons and
   deletion rules. For example, the
   [deployment change check](../../rust/crates/engine/src/validation/deployment.rs#L10)
   already has the old and new source. No new index is needed for that comparison. A Rust
   wrapper around a `u32` alone gives no range guarantee.
3. In [the second pass](../../rust/crates/engine/src/writer.rs#L303), use the
   [fully staged proposal](../../rust/crates/engine/src/laws.rs#L71) for references, pins,
   competing claims and affected existing owners. Check both a new forward against unchanged
   settings and new settings against unchanged forwards. Also test a simultaneous release and
   replacement in both mutation orders. Rejection must discard just this operation.
4. Keep [replay](../../rust/crates/engine/src/replay.rs#L58) a separate trust boundary. It
   verifies block and version structure and reapplies accepted history. Re-running today's
   authorization, time or host checks on old events would make recovery depend on today's
   environment. Decide how to detect pre-existing invalid state before tightening admission on
   existing stores.

I would retain the hand-written operation paths. The practical use for the inventory is to
make each law traceable to the admitting writers, affected dependents and a refusal or
construction test. There is no need for runtime law discovery or defensive checks at every
read.

## Changes I would make to the specification

### Resolve the seven disagreements in three decisions

**Five sibling-name laws.** In the E2E language guide (`docs/laws.md`, “unique”), a tuple
containing an absent optional component does not collide. The
[asset rule](../../datamodel/entities/core/asset.dm#L18) and its counterparts for asset
directories, secrets, plain values and vault directories use an optional parent. That permits
two files of the same kind named `x` at the root.
[Rust treats root as a shared parent](../../rust/crates/engine/src/laws/files.rs#L45), which
is the behaviour I would keep.

> Within a space and namespace, a parent and name identify at most one entry. Two missing
parents denote the same root. Assets and asset directories share one namespace. Secrets, plain
values and vault directories share another.

Use separate filtered unique clauses for root and non-root entries with the current DSL.
Retain the cross-kind checks. Avoid changing the default for unrelated optional fields, where
multiple absent names are useful.

**One deployment reference.**
[Instance.DeploymentRef](../../datamodel/entities/core/instance.dm#L23) implies a live
deployment in the post-operation state.
[Rust requires liveness on creation](../../rust/crates/engine/src/validation.rs#L523) and
resolves a specific version thereafter. The
[eviction test](../../rust/crates/engine/src/integration/scheduler.rs#L600) relies on being
able to finish after deletion.

> Creating an instance requires a live deployment and a retained version on the assigned node.
Its deployment ID and version never change. Keep that version resolvable until the instance is
final. A deletion of the current deployment does not invalidate this pin.

Let a historical ID carry identity without implying liveness. State separately which retained
facts final instances and projections still need. Specify projection references relative to
the source head, since a recipient can legitimately lack the target leaf.

**One agent transition.** The [graph](../../datamodel/entities/core/agent_session.dm#L27)
permits `Approved → Rejected`. The
[decision path](../../rust/crates/engine/src/submission/users.rs#L174) and
[session operator](../../rust/crates/engine/src/operators/sessions.rs#L48) distinguish
rejecting a pending request from revoking an already approved session. Keep that distinction
and remove the extra edge unless an actual operation needs it. Record expiry as a condition
for use. Elapsed time alone does not author a status change.

### Keep the substance, simplify the wording

| Area | Recommended contract |
|---|---|
| [Deployment identity](../../datamodel/entities/core/deployment.dm#L379) | On `Deployment`, write `unique (space_id, name)`. A second deployment in the same space cannot claim the name, even on a different node. The existing join through `Space` adds no condition beyond the implied reference law. Preserve the diagnostic mapping when relocating G2.1. Treat name immutability as a separate decision. Keep it if the name is a stable routing identity. |
| [Source changes](../../datamodel/entities/core/deployment.dm#L315) | “If the result is stopped and the source identity changes, the resulting workload version is empty.” Define identity by variant and canonical repository, plus flake path and target for Nix. This makes changing any one component meaningful. Decide whether an explicit new version in the same write should be allowed. |
| [Command arguments](../../datamodel/entities/core/deployment.dm#L129) | “An empty override uses the image default. Otherwise the first element names an executable. Preserve all subsequent arguments literally.” Empty and space-padded arguments can be intentional. Keep this separate from environment key validity. |
| [Draining and resources](../../datamodel/entities/core/deployment.dm#L357) | Keep both as change rules. A deployment write on a draining node must leave it stopped. Starting a drain does not instantly invalidate running deployments. A new or changed reservation must fit reported capacity. A later capacity decrease cannot prevent an unrelated stop. The scheduler considers aggregate reservations. A CPU limit is distinct from a reservation. |
| [Domain and listener claims](../../datamodel/entities/core/deployment.dm#L332) | Keep the different scopes for route, certificate source and ACME challenge. Specify canonical hostnames and path equality, prefix overlap, default ports and the lifetime of claims during rollout. [Current wildcard matching](../../rust/crates/engine/src/policies.rs#L114) lets `*.example.org` cover `a.b.example.org` and excludes the apex. Document this choice. Preserve checks against versions in use when policy changes. |
| [Users](../../datamodel/entities/core/user.dm#L37) | Give `UserStatus` one graph. Start unapproved from an invite or active through root provisioning. Approve or reject an unapproved account. An active account can enter recovery and return to active. Rejection is terminal. Keep operation-specific authorship and grant rules separate. Make credential creation time immutable by surviving **credential ID**, so deleting or reordering another credential cannot change its meaning. |
| [Admin continuity](../../datamodel/entities/core/authz_grant.dm#L87) | Keep `admin_remains` narrow. If an eligible grant holder existed before the write, at least one must remain after it. Recovery-locked users count here even though [only active users can use sessions](../../rust/crates/engine/src/permissions.rs#L114). Document the independent route to recover the last administrator. Requiring a working login at every step could block that recovery. |
| [Asset content](../../datamodel/entities/core/asset_content.dm#L34) | Split the lifecycle paragraph. Ownership and destination access are policy. Expiry and current attachment are preconditions. Claim and asset write are one atomic effect. Reclamation depends on retained versions. Mark deletion as future work. Uniqueness over current rows cannot guarantee permanent key non-reuse. |
| [ACME](../../datamodel/entities/core/acme_issuance_attempt.dm#L141) and [directory ancestry](../../datamodel/entities/core/vault_directory.dm#L26) | Requiring the initiator to be a responder already implies a nonempty list. A cycle includes a directory as its own parent. Keep separate clauses only if their more specific errors are useful. Retire unused identifiers without recycling their tags. |

### Add or promote these guarantees

Some are already implemented or present in comments. Giving them explicit scope makes the
intended contract easier to test.

- **Stored secrets.** [Rust checks](../../rust/crates/engine/src/validation.rs#L247) that
  stored secrets have a sealed payload and no plaintext. Make the
  [comment](../../datamodel/entities/core/secret.dm#L12) a named invariant over persisted
  versions and event bodies. Separate the input and redacted output forms. Applying that
  invariant to every request would reject valid writes.
- **Invite redemption.**
  [The redemption paths](../../rust/crates/engine/src/submission/invites.rs#L80) already know
  the accepted subject and invite. Require exactly one increment for that link in the same
  block as each successful redemption, and none on refusal. Require a live, unspent link at
  the operation time. Monotonicity alone allows invented uses. Keep the count
  primary-authored.
- **Provisioning.** A fixed singleton ID limits cardinality. It cannot require the row to
  exist. State when configuration must exist and when
  [at least one root key](../../datamodel/entities/core/root_key.dm#L59) must remain
  unrevoked. Allow genesis before the first key. If one node must own the primary role after
  provisioning, define that separately from
  [the ban on draining a primary](../../datamodel/entities/core/node.dm#L126) and specify how
  role transfer works.
- **Membership and storage.** Promote the
  [common underlay address family](../../rust/crates/engine/src/validation.rs#L489) for
  enrolling nodes and members to a named rule with the exact membership set. Add the
  space-zero prohibition to `Asset` itself, matching
  [file validation](../../rust/crates/engine/src/validation.rs#L258). Specify that only
  provisioning may mint a built-in policy.
- **Time and identity.** State session validity at use, who may revoke, and which clock
  governs a deadline. Keep historical authorship meaningful after expiry. For agent and
  instance sessions spell out the delegation and pinned service-account conditions. Record a
  revocation or expiry effect on existing subscriptions.

### What the law list misses

The language guide's reference policy explicitly includes a key in a union alternative. The
local E2E analyser (`crates/e2e-core/src/laws.rs`, `reference`) recognizes direct, list and
array keys after optional handling. Its inventory omits these union cases.

| Field | Recommended treatment |
|---|---|
| [AuthzEntityRef.target](../../datamodel/entities/core/authz.dm#L170) | Require the selected deployment or service account to exist. [Rust already tracks both alternatives](../../rust/crates/engine/src/references.rs#L173). Include targets inside templates, argument bindings and offers. Add an analyser regression case for this field. |
| [EventHeader.session](../../datamodel/block/block.dm#L122), [write metadata](../../datamodel/materialised/write_metadata.dm#L31) and [protocol session](../../datamodel/protocols/common.dm#L10) | Bind the selected session kind to its author at admission. Distinguish a current session reference from retained evidence of who acted. Decide the lifetime for each before making all three unconditional live references. |

The tool's omission is a coverage issue in its own right. Treat the 470 identities as a
reproducible starting point for future audits.

## Access policy belongs in the spec

**Use `policy` to name an authorization decision and `authorize` to attach it to an operation
or read.** Start with named prose and examples, checked for coverage at design time. Keep Rust
responsible for the evaluator, indexes and control flow. The stored grants, templates, node
access policies and domain policies are data. Their schemas alone do not tell an implementer
which capability a particular action requires.

| Question | Example | Where it belongs |
|---|---|---|
| Can this value, transition or resulting state exist? | A deployment may only be placed where an effective node policy allows it. A grant's subject selector must be valid. | Existing value, instance, entity or global law |
| Who may request or observe this? | A human cluster admin may approve a user. A caller may see a secret's name without being allowed to reveal its value. | Named access policy attached to a write, query, subscription or field |
| Is this an admissible invocation? | Approval grants may name only the pending user. The link must be unexpired at the operation time. | Operation rule, initially prose on the operation |
| What must happen together? | The approver authors the decision and optional grants. A successful invite redemption also has a primary-authored usage update. | Operation effects and authorship |
| Can this host fulfil the request? | The requested local listener can actually be bound. | Host precondition and failure handling |

The distinction matters when one state looks identical after different actions. Two callers
could propose the very same valid approval. Only the administrator may submit it. Conversely,
an authorized administrator can still propose a grant with malformed selectors.

### A small DSL extension

This is illustrative syntax for
[UserApproval@62](../../datamodel/protocols/client/writes.dm#L133). It is not accepted by the
current parser. Reuse the existing operation ID. Give a policy its own stable identity when it
becomes externally addressable.

```text
policy ClusterAdmin {
    prose "Resolve a valid session at the operation time in the pre-operation state.
           Its subject is an active user, acting without delegation, with effective
           Create on Access in space 0."
}

operation UserApproval@62 {
    authorize ClusterAdmin
    // Existing messages and transitions.
}
```

Attach these requirements to the operation alongside the policy.

- A decision updates one user. An unapproved user may become active or rejected. A recovering
  user may become active. Only first approval may include new grants, each for exactly this
  user and without a built-in marker.
- Preserve credentials from storage. Accept the decision and chosen grants together under the
  approver's authorship. Check the grant laws in the complete proposal. See
  [the implementation](../../rust/crates/engine/src/submission/users.rs#L33) and
  [the test](../../rust/crates/engine/src/integration/permissions.rs#L529).

For [EntityWrites@30](../../datamodel/protocols/client/writes.dm#L13), attach one named policy
with explicit cases by mutation and entity, including actions on related resources. All cases
must pass. Use the saved owner and any requested destination. An omitted policy should fail
the specification coverage check. Give operations available before sign-in an explicit public
or proof-based policy, and describe primary-only consequences separately. The existing Rust
evaluator can continue to implement those decisions.

### Decisions the first policy catalogue should record

| Area | Behaviour or unresolved choice |
|---|---|
| Principal and time | [Resolve the binding](../../rust/crates/engine/src/permissions.rs#L63) on use. An agent acts with delegation. An instance derives its service account from the pinned deployment. Author, session kind and principal must agree. Specify the exact expiry boundary and describe node, invite, root key and primary identities separately. |
| Effective grants | [The evaluator](../../rust/crates/engine/src/permissions/rules.rs#L110) starts with default denial, subject to explicit service-account self rights and resource restrictions. Applicable denies win. A delegated allow needs the delegation flag. State the exact selector and exclusion semantics. Define cluster admin once and reference it from each applicable operation. |
| Snapshot | Use the state before the current write for authority and the entire proposal for validity. [Existing tests](../../rust/crates/engine/src/integration/permissions.rs#L158) exercise earlier changes in the same block and [atomic administrator replacement](../../rust/crates/engine/src/integration/permissions.rs#L200). Use the committed head for ordinary published reads. |
| Deployment capabilities | [Rust checks](../../rust/crates/engine/src/permissions/writes.rs#L208) privileged features on the saved and proposed deployment. It requires `View` for newly referenced files by **series and ID**, ignoring version. Decide whether someone who lost visibility may repin to a newer version of the same ID. I would check changed pins by version and leave untouched pins alone. Cover same-operation secret rotation explicitly. |
| Observations | [Asset download and secret reveal](../../rust/crates/engine/src/permissions.rs#L329) use different capabilities. Internal secrets are excluded. Specify existence visibility, listing, field redaction, history, downloads and reveal separately. [Space visibility](../../rust/crates/engine/src/permissions/rules.rs#L144) uses a matching allow for discovery. It cannot stand in for permission to inspect every row. |
| Ongoing subscriptions | Specify how [viewer scope](../../rust/crates/projection/src/viewer.rs#L37) changes on grant edits, session expiry, revocation and recovery. Define the last permitted head, removals or reset, and what a reconnect can resume. Use paired positive and negative tests for the same request under different identities. |

### Refusals need a separate audit trail

[The wire spec](../../datamodel/wire/write.dm#L7) already separates malformed requests,
operation rules, access denials, stale versions and law violations. Keep that distinction. It
also puts value-law failures before authorization, whereas ordinary Rust submission authorizes
before the entity validation pass. Choose one externally observable order and test a request
that is both unauthorized and invalid. I favour decoding and request-only shape checks first,
then access before any state-dependent diagnostic.

[The current tunnel](../../rust/crates/runtime/src/tunnel.rs#L171) can report an empty,
truncated law list for invalid, missing or referenced data. That makes a correctly refused
write hard to trace. Carry a stable law identity and mutation path for safe validation errors,
preserve operation-rule IDs, and keep denial details from disclosing hidden rows. Policy IDs
can remain internal to diagnostics and tests.

## Suggested order of work

1. Turn the high-priority probes into rejection tests beside the corresponding fixes. Keep the
   positive toggle, permitted alternatives and simultaneous replacement cases. Verify that a
   refused operation leaves earlier accepted work intact.
2. Resolve the three model disagreements and fix the union-reference inventory. Then trim the
   redundant clauses and clarify the source, command, path and listener wording.
3. Add policy declarations first for user approval, deployment writes, secret reveal and
   subscriptions. These exercise four different decisions. Check that every exposed operation
   names its policy, then extend the catalogue to the remaining paths.
4. Track coverage by stable identity and operation. A test of a neighbouring constraint or a
   producer that happens to set a default is weak evidence for an independent law.
