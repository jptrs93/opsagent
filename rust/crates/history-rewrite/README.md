# Offline history rewrite

**Format 4 cannot be upgraded yet.** Both v0.0.666 and v0.0.667 predate
the [control sequence](../../../spec/index.html#control-sequence). The
reader refuses their founding control record or root key at block 1.
A format 4 history without either record is also ineligible. No output
directory is created. A current format 5 history needs no rewrite.

## Inspecting a log

Build with `cargo build --release -p history_rewrite` from `rust/`.
Stop the writer first or inspect a consistent copy containing `log.id`
and all `*.log` files. Both commands acquire the writer lock. Use a
single self-hosted cluster. Neither command takes a root credential.

```sh
history-rewrite dry-run DATA [--public-origin ORIGIN]
history-rewrite run DATA --out NEW_DIRECTORY [--public-origin ORIGIN]
```

A dry run checks the log format, scans records and reports refusals.
A successful scan of current data does not verify the entire history.
The optional origin supplies the existing WebAuthn origin for the
settings conversion. It cannot enable conversion of an old cluster.

## Conversion work still required

- Define the founding decision, the new cluster ID and how participants
  establish trust in it. Earlier sealed material depends on the old ID.
- Convert principal keys, transport identities, custody entitlements,
  key slots and recovery copies together. Account for earlier key
  rotations and signatures. Never infer the format from a custody
  payload that also decodes under the new schema.
- Map grants and templates to their owning scopes and convert resource
  placements and pins. Verify that the conversion preserves authority.
- Exercise successful end-to-end replay and worker reconnection against
  fixtures from a released cluster before enabling an upgrade.

## Existing conversion machinery

[The reader](src/legacy.rs) verifies the two old stream hashes and
write counts. [Request conversion](src/requests.rs) joins writes that
span the streams, preserves both orders and assigns nonces. Ambiguous
matches, conflicting orders and duplicate signed custody requests fail.

[Account conversion](src/passwords.rs) removes password hashes, splits
profiles from users and drops password-only writes.
[Lifecycle conversion](src/lifecycle.rs) translates old timestamps
into explicit statuses. The [plan](src/plan.rs) tracks omitted records,
changed settings and affected credentials. These conversions can be
tested independently of the missing founding decision.

[Writing](src/write.rs) and [checking](src/check.rs) are gated on an
eligible source. The writer rebuilds materialised state in a new
directory. The checker compares retained events, reproduces the redacted
history and replays the new log against the rebuilt state.

## Steps

| Step | Entity and path | What it does |
| --- | --- | --- |
| `node-wg-public-key-bytes` | `Node`, `[3, 4, 3]` | The WireGuard key as 32 bytes |
| `node-status-failures` | `NodeReportedStatus`, `[2, 4]` | The list of a part and a text becomes one value for each part |
| `node-status-runtime-versions` | `NodeReportedStatus`, `[2, 6]` | The line `containerd V, runc V` becomes a record of two versions |
| `node-status-proxy-network-diagnostics` | `NodeReportedStatus`, `[2, 5, 3, 6]` | Removes the list of texts |
| `instance-status-network-diagnostics` | `InstanceStatus`, `[2, 4, 6]` | Removes the list of texts |
| `node-invite-key-remove-ca` | `NodeInviteKey`, `[5]` | Removes the old CA fingerprint |
| `acme-failure-reason` | `AcmeIssuanceAttempt`, `[10]` | The text of the reason becomes a value |

The conversion compares the entire text against messages from the earlier release.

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

## Adding a step

Declare a step in [`STEPS`](src/steps.rs). Put its field conversion
under [`src/steps/`](src/steps) when it needs a dedicated function.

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

The [tests](src/tests.rs) exercise the lock and refusal paths, format 4
stream hashes, request ordering and field conversions. Add a fixture
from the previous release and compare the converted bytes with the
current encoding.
