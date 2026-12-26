# Offline history rewrite

**Status.** The rewrite to the control model is **planned** and not built.
The tool stops with one error, `the conversion of an earlier cluster to
the control model is not built yet`, at the first record of the earlier
form that it reads: the control record that founds the history or its
root key. Both are in block 1, so the scan refuses the history before
anything is written. The rest of this document describes the rewrite to
the earlier key design. See
[control, authority and key custody](../../../docs/future-work/control-and-custody.md).

The conversion has to do the following. None of it is designed yet.

- Build the founding decision from the control record and the root key
  of the earlier form: the root signers, the wrapping recipients, the
  leader's principal and the cluster CA.
- Give a new answer for the cluster ID. The cluster ID of the control
  model is the control head at sequence 1, which an earlier history does
  not have. The trust pin of each worker and the material sealed under
  the earlier ID depend on that answer.
- Convert the custody records, the node seeds and the leader's
  principal.
- Recognise an earlier history by its founding record and never by a
  payload. A custody payload of the earlier form can decode as one of
  the current form, so a tool that does not convert an earlier history
  refuses it.

This tool upgrades the trusted, single-epoch clusters running v0.0.666
from tenant record format 4 to format 5. It runs offline once per cluster.
No other crate depends on this one.

## Commands

Build with `cargo build --release -p history_rewrite` from `rust/`.
Use a consistent copy of the block log for the first dry run. Both
commands acquire the writer lock and use normal log recovery, which can
truncate an incomplete final group. Never run them on a live directory.
The copy needs `log.id`, every `*.log` file and the matching `master.key`.
Run the tool on a trusted offline host. Keep the original founding
credential in a separate private file. For a cluster imported from Go,
use the [printed form](../../../docs/engineering/go-migration-preparation.md)
with upper-case letters, groups of five and dashes. The control key
depends on that exact text.

Format 4 allowed an administrator to rotate the recovery credential
while the founding key retained control authority. The scan refuses
such histories and identifies the first affected block. Preserve the
original log and both credentials for a separate migration. A later
CA decision cannot supply the missing authorisation for an earlier
root replacement.

```sh
history-rewrite dry-run /path/to/log-copy --root-key-file /private/founder --public-origin https://deploy.example.org
history-rewrite run /path/to/stopped-primary --out /path/to/new-log --root-key-file /private/founder --public-origin https://deploy.example.org
```

Supply the exact origin already used in the browser, including the
scheme and any non-default port. Omit paths and trailing slashes.
WebAuthn uses the full DNS hostname as the relying party ID. The tool
accepts HTTPS or HTTP on localhost. An incorrect origin can invalidate
existing passkeys. A cluster with no WebAuthn credentials may omit the
flag. The origin is written into every version of `SystemConfig`.

Review the dry run before stopping the primary for the actual rewrite.
It lists the steps, changed times, affected records and unsupported
signatures without revealing keys or status text. An unrecognised
failure or ACME reason maps to `Unknown`. The report lists the entities
and blocks affected. A refusal returns a non-zero status. Investigate
the reported data before extending the migration.

The dry run rebuilds state in a temporary directory. Allow space for a
MatDB copy. It checks the founder against the existing control public
key, matches the active root to the founding commitment and verifies
the recovery slots and custodial recovery copies with the founding
credential. It unlocks the machine slots and reads the encrypted internal
CA certificate. It reports the public key fingerprint without signing.
Compare it with an enrolled worker's `member/ca.pem` before proceeding.

```sh
openssl x509 -in member/ca.pem -pubkey -noout | openssl pkey -pubin -outform DER | openssl dgst -sha256
```

The scan verifies the founding record, both format 4 stream hash chains
and write counts. It checks the converted payloads, request times and
nonce assignments. It does not reconstruct the old state roots. Only
`run` replays the output and verifies the retained custody proofs.

The output directory must be new. The command repeats the scan on the
stopped source, then writes a new physical log with its own `log.id`,
a rebuilt MatDB file per tenant and a checked `rewrite.txt` report.
A format 5 log needs no rewrite. The tool does not switch the primary
to the new directory, copy local key material or move backups. Keep the
original data directory for rollback and preserve the cluster's local
files when installing the new log. Never mix the two logs or their MatDB
files. Only use a result from a successful run.

## What changes

- Format 5 keeps a single ordered list of writes. Each write advances
  the global sequence once, even when it changes both core and reported
  state. The dry run counts writes and shows how many were rejoined.
- Both kinds of mutation pass through the [field conversions](src/steps.rs)
  below. Each submitted request receives a deterministic eight-byte nonce
  in log order. The tool substitutes the block time for an unsigned author time
  outside the five-minute admission window and reports how often this
  happened. Leader-generated events keep their original headers.
- Historical `RevokeSession` and `RevokeAgentSession` writes gain nonces
  and retain their original session IDs. Trusted replay preserves
  `DeletePasskey` and `ViewedUpdates`, including a single write that
  revoked several links.
- A historical link key creation gets its own operation ID. A signed
  custody acquisition uses the zero nonce. The engine reconstructs the
  original `OpenDeploy/node-write/v1` input on replay, using the operation
  ID from the proposal header and omitting the default nonce. The original
  signature must still verify.
- The founding record and its signatures remain byte-for-byte unchanged.
  The tenant ID is stable. [Engine::restate](../engine/src/replay.rs)
  rebuilds both history hashes, state roots and unsigned seals.
- After conversion, the founder signs a control successor that pins the
  existing internal CA. The leader stays in place. This adds one block
  and one write in epoch 2, using the time of the last retained block.
  The report lists the retained counts before this addition.
  Existing machine and recovery key slots remain valid.
- The built-in `cluster_admin` template gains `custody.rotate` for the
  cluster, including system custody. The rule does not delegate to agents.
  Other templates and all grant records stay unchanged.
- Node invitation copies lose the old CA field. Reissue outstanding links.
  New workers receive the authenticated policy when collecting certificates.

### User sign-in and recovery

Review the warning about users without a sign-in key before switching
logs. The dry run lists each non-rejected user ID with no active
permanent key, including accounts awaiting approval or recovery. An
active WebAuthn, P-256 or external signing key counts. This check cannot
confirm possession of the private key. Ensure an administrator can sign
in or recover access with the independently held root key.

The [account conversion](src/passwords.rs) discards `password_hash@5`
from every `User` version after checking the original stream hashes.
The report counts each occurrence, including a hash repeated on a
profile update. It never prints hashes. The rewrite also discards the
old `require_passkey` setting and bearer strings on user, node and agent
invitations and recoveries. Replace all URLs that used those bearers.
An open parent retains its owner, limits and uses. Register a new copy
against that parent to share a replacement URL.

A password-only mutation disappears. A mixed write keeps its other
mutations, including recovery, grants and read sessions. The rewrite
omits writes and blocks left empty, renumbers subsequent profile
versions, writes and blocks, and preserves the original acceptance
times. The dry run reports how many writes and blocks disappear.
Retained writes keep their historical operation IDs, including
`PasswordLogin` for an existing session. A historical `CreateAgentSession`
keeps operation 26 and its user session reference. It grants no signing
key. New agent sessions require an invitation and approval.

### Lifecycle status

The [lifecycle conversion](src/lifecycle.rs) runs on every affected
format 4 entity version after checking the original stream hashes.
It uses the source format because a timestamp can have the same wire
encoding as a status. The dry run reports the number of records under
`lifecycle-status`. Format 5 records are never converted again.

| Entity | Format 5 status |
| --- | --- |
| `RootKey`, `UserKey`, `UserSession`, `UserInvite`, `NodeInvite`, `AgentSessionInvite` | `Revoked` when `revoked_at` was present, otherwise `Active` |
| `UserRecovery` | `Redeemed` if used, `Revoked` if revoked, otherwise `Active` |
| `AgentSession` | `Approved` with a token becomes `Active`, including self-created sessions. All other statuses stay unchanged |

The new records omit the old lifecycle timestamps. The acceptance time
of each transition remains in the block history. The founding root
commitment still uses the original active root fields, which omitted
the revocation timestamp.

The rewrite preserves user and agent bearer hashes. The lifetime is
the original expiry minus the activation block time, capped at 48 hours
for users and six hours for agents. Revocation retains that lifetime.
Other writes retain their original session IDs. Legacy sessions
remain independent of signing keys.

Format 4 minted the agent bearer at collection. The rewrite preserves
it from that version onwards. A pending or approved request
that was never collected has no token. It cannot be collected after
the upgrade. The agent must make a new request.

### Restoring order

Format 4 stored two ordered lists per block. A write touching both
streams appeared once in each with the same header and signature.
The [merge](src/requests.rs) requires a matching header to occur exactly
once in each list and checks that the signatures agree. It joins these
halves before assigning any nonce or changing any author time.

Each original list retains its order. Format 4 recorded no order between
unrelated writes in different streams. The tool takes core writes first,
inserting earlier reports before each shared write and appending any
remaining reports at the end. Within each shared write it keeps the
core mutations in order followed by the reported mutations in order.

The [checks](src/check.rs) compare the retained writes in order, including
unchanged signatures and fields outside the conversions. They check
canonical payloads and independently reproduce the core hash from the
redacted stream. An empty engine recovers the output with normal control
verification and must reach the same sealed head as the rebuilt MatDB.

## What is refused

- A common header repeated in either list, unequal signatures on a
  shared header or shared headers that occur in conflicting orders.
  Repeated headers present only in one list remain distinct writes.
- A signed block, any verified-write epoch, a successor control record or
  any event signature other than the supported custody proof. The tool
  cannot re-sign changed statements. Two signed acquisitions from the
  same node at the same author time would reuse the zero nonce and are
  refused.
- Mixed log formats, an unknown format, an invalid founding record or a
  payload that the target release cannot reproduce.
- A recovery marked both revoked and redeemed, or a pending or rejected
  agent session holding a token.
- An invalid user version sequence, an empty or malformed password hash
  field, or a `ChangePassword` that also changes profile fields.
- A session bearer already expired at activation or revoked without
  its activation, or a `UserSigningKey` or `AgentSigningKey`. The
  released trusted mode issued read bearers only.
- Mixed forms of a converted field, a field in neither form, or two
  entities that would share a unique index key.
- A settings version left unchanged by removing `require_passkey`.
  Redacted replay rejects such a version. Omitting it would require
  remapping settings pins on asset content and archived chunks.
- An invalid public origin, an origin without settings or an omitted
  origin on a history containing WebAuthn keys.

## Steps

| Step | Entity and path | What it does |
| --- | --- | --- |
| `node-wg-public-key-bytes` | `Node`, `[3, 4, 3]` | The WireGuard key as 32 bytes |
| `node-status-failures` | `NodeReportedStatus`, `[2, 4]` | The list of a part and a text becomes one value for each part |
| `node-status-runtime-versions` | `NodeReportedStatus`, `[2, 6]` | The line `containerd V, runc V` becomes a record of two versions |
| `node-status-proxy-network-diagnostics` | `NodeReportedStatus`, `[2, 5, 3, 6]` | Removes the list of texts |
| `instance-status-network-diagnostics` | `InstanceStatus`, `[2, 4, 6]` | Removes the list of texts |
| `acme-failure-reason` | `AcmeIssuanceAttempt`, `[10]` | The text of the reason becomes a value |

A text becomes a value only when the whole text is one a release wrote:

- A failure of the proxy: `the proxy crashed` is `Crashed`, and
  `the image of the proxy could not be prepared` is `ImageFailed`. Every
  other failure text held the detail of an error, and it becomes
  `Unknown`.
- A reason of a failed attempt: `no route claims the hostname` is
  `HostnameUnclaimed`. `the challenge method or publisher changed` and
  `the routes of the hostname state another method` are
  `PublisherChanged`. `the attempt passed its deadline` is
  `DeadlineExceeded`, `the initiator disconnected` is
  `InitiatorDisconnected` and `the initiator holds no order for this
  attempt` is `OrderLost`. Every other text becomes `Unknown`.
- A line of runtimes is `containerd V`, `runc V` or both joined by a
  comma and a space, with each `V` in the form of a software version.
  Any other line is a field in neither form, and the run is refused.

## Workers

A worker keeps its founding record and checks the new policy against its local CA. The
[tests](src/tests.rs) send the rewritten history to a worker in both
projection and redacted modes and check rejection of a different cluster.

## Adding a step

A step is one file under [`src/steps/`](src/steps) and one line in
`STEPS`:

```rust
pub(super) const STEP: Step = Step {
    name: "node-wg-public-key-bytes",
    entity_type: EntityType::Node as u32,
    path: &[3, 4, 3],
    leaf,
    unknown: None,
    names_absent: true,
    unique: Some(member_key),
};
```

- `path` holds the tags from the payload down to the field. The payload
  of an entity with a redacted partition holds that partition at tag 2
  and the rest at tag 3. An entity of the reported tree is named the same
  way.
- `leaf` gets the bytes of the field as the history holds them and
  returns the new bytes, or none to remove the field. It reads the old
  form from the raw bytes. No type of the old form enters the data model.
- `leaf` returns an error for bytes that are not in the old form. The
  payload then counts as new when the current release reads it, and as
  neither form when it does not.
- A list is one field, so a leaf at a list gets every item. The new
  bytes are written as a field of bytes under the same tag. To change a
  field into a number, or to move it to another tag, point `path` at the
  record around it and write that record again. A path names at least
  one tag, so the record around a field is never the payload itself.
- The walk keeps every record on the path, even an empty one. A run is
  refused if the current release leaves that record out.

- `unknown` says whether the old bytes hold a text that `leaf` states as
  `Unknown`. `dry-run` counts such a payload and names its entity.
- `names_absent` makes `dry-run` name each entity whose payloads do not
  hold the field. It is false for a field most payloads do not hold.

A payload without the field is in both forms. A step whose leaf always
removes the field is applied when no payload holds the field.

The tests in [`src/tests.rs`](src/tests.rs) write a history in the old
form by hand, run the rewrite and compare the result with the blocks
the current engine writes for the same events.
