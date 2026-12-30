# Sprint brief: mutation cap and view-based ingress

Status: built on 24 December 2026. The cap, the eight stages, the
allocation check and the measurements are done. The verifier and the
projections read views as well, with one form of each check. See
[primary networking](../engineering/primary-networking.md#limits-and-lifecycle)
and the [views note](../engineering/encoded-entity-views.md#what-a-peer-sends)
for the result. The items under [decisions for the owner](#decisions-for-the-owner)
were taken as proposed and await confirmation. These parts differ from
the brief or remain open:

- The decisions of the control sequence are decoded owned, since
  [control replay](../../rust/crates/control/README.md) takes owned
  records. Those records come from blocks. A decision that a peer
  submits is copied at the tunnel within the limit of 4,096 list items.
- The confirmation of a custody mint carries a proposal that the engine
  reads as signed evidence and does not apply. The tunnel copies the
  confirmation within the same limit.
- A write of mutations without an entity reads slower through views
  than through owned records. See the [measurements](../engineering/encoded-entity-views.md#measurements-of-24-december-2026).
- The benchmark of a write stops at the operation that the tunnel hands
  to the engine. The engine time for a write of 4,096 mutations is not
  measured.
- The VM suite has not run on the result.

The sprint has two parts. The first adds a hard cap on the mutations of
one write. The second moves everything a leader receives from a peer onto
[typed views](../engineering/encoded-entity-views.md), and then removes
the decode budget. The parts are independent. The cap ships first.

## Starting point

The views of stored entities are committed (`b581792e`). The replacement
of a leader and the restore of custody by the root add these to the
scope:

| Addition | Where it falls |
| --- | --- |
| `RestoreCustody`, whose request holds a list of transfers and a root signature | Stages 2 and 3. It is a small request with a list, the kind a split by size would have missed |
| The check of the effects of a control decision decodes the visible part of each mutation into an owned record (`control/effects.rs`) | Stage 8 |
| The offline replacement of a leader applies its write to the engine directly (`primary/src/replacement.rs`) | Not a frame from a peer. The cap and the frame layer do not apply. Its entities take the path of an authored write in stage 4 |

## Why

A leader decodes a peer's message into owned Rust structs. A list item
costs one byte to send and the size of its struct in memory, so the
[decode budget](../engineering/primary-networking.md#limits-and-lifecycle)
limits what one frame may build to 16 times its length, and at least
1 MiB. The views replaced owned decoding for stored entities. They did
not change what a leader does with bytes from a peer:

| Input from a peer | Decoded today |
| --- | --- |
| Protocol messages | Owned structs. No views are generated for them |
| Entities of a write | Owned `Entity` at the tunnel, kept owned through admission |
| Proposals the engine opens itself: a signed link, its key and its redemption | Owned, each under a budget of its own |
| A worker's answer to a log or metrics query | Owned lists, then encoded again for the client |

Three things follow from that.

- **The budget has a semantic side effect.** A write of the smallest
  creates is refused as malformed above 2,788 mutations, from memory
  accounting alone.
- **The bytes received are not the bytes kept.** The owned path decodes
  and encodes again, and relies on that being the identity.
  `CopyKey::from_create` checks it explicitly.
- **Nothing limits the mutations of a write.** The message limit is
  8 MiB and the smallest mutation is about 13 bytes, so one write can
  hold about 645,000 updates or deletes. The engine thread admits a write
  in one go and builds state for each mutation.

## The rule after the sprint

Memory allocated on behalf of a peer is the buffer the peer sent.
Anything larger is allocated by code that chose its size.

| Data | Form |
| --- | --- |
| Received from a peer by a leader | A validated view over the frame |
| Authored by this process: engine mutations, replies, client requests | Owned struct, encoded once |
| Derived state: indexes, law state, scheduler state | Hand-written Rust types, never wire-shaped |
| Final consumers and offline tools: the client, the history rewrite, the migration tool, tests | Owned decoding stays |

A handler either passes the view where it passes the owned payload now,
or reads fields into a type of its own. No generic owned decode runs on
bytes from a peer.

## Part 1: the mutation cap

**The limit.** A write a peer sends holds at most 4,096 mutations. A
function of the operation returns the cap, so one operation can get a
value of its own later. No operation has an override at the start.

**What it is.** An admission limit of the leader. It is not a validity
rule of the log. Replay, standbys and the history rewrite do not check
it, and existing history that holds a larger write stays valid.

**What it covers.** Every `ProposedWrite` that arrives in a frame: the
opening of a write, a continuation that carries one, a signed link, a
link key, an enrolment request, a write of the root and a member's
write. The protocol declarations name `ProposedWrite` in 10 files. A write the engine authors itself is not capped, and neither is
the offline replacement of a leader, which is not a frame.

**Where it is checked.** Once, at the frame boundary, before any entity
is decoded. The check must cover every carrier without a hand-kept list,
so a carrier added later cannot skip it. Generate the accessor that
lists the writes of a message from the protocol declarations. In part 2
the check moves into the validation of the frame.

**The refusal.** The write is answered as malformed and the tunnel stays
open, as a write over its decode budget is now. The refusal spends
nothing from the request limiter. Use a typed reason. Do not add an
`Error::Invalid`. See [the reason of the refusal](#decisions-for-the-owner).

**Before fixing the number.** Check the largest legitimate write.

- A worker sends one status in each write (`flush` in
  `rust/crates/worker/src/status.rs`), so status writes are not affected.
- Not checked: the largest write that applying configuration code
  produces, a chunk inventory and a report of uploads. Measure each on a
  large fixture. If one can exceed 4,096, it gets an override, or the
  sender splits it.

**Done when**

- A write of 4,096 mutations is admitted and one of 4,097 is refused
  with the typed reason, for each kind of carrier.
- The engine thread does no work for a refused write.
- The limit is listed beside the other
  [admission limits](../engineering/primary-networking.md#admission-limits),
  and [runtime resource limits](runtime-resource-limits.md) no longer
  says that the number of mutations is not limited.

## Part 2: views for what a leader receives

The stages are in order. Each leaves the tree working.

### Stage 1: a view of peer bytes is validated by its type

An accessor of a view assumes valid bytes and panics otherwise. The
difference between `validate` and `index` is a doc comment today. Before
more code holds views of peer bytes:

- Only the frame decoder produces a view of bytes from a peer.
- `index` and `index_ref` are reachable only where the bytes are this
  process's own output or come from its store: the store, the pending
  block and a write the engine authored.
- Extend `validation_matches_the_owned_decoder` in
  `rust/crates/datamodel/tests/views.rs` to every record that has a
  view. It covers a deployment and an instance status now. A view that
  accepts what the owned decoder refuses lets a leader admit a write
  that another reader rejects.

### Stage 2: views for protocol records

`generate_views.py` emits the entity modules only. Extend it to the
protocol, wire and block declarations, including the union of the
messages of each operation.

- The recursive `ProjectionNode` keeps its limit of 64 levels. A leader
  sends it and does not receive it, so it may stay out.
- A view borrows the `Bytes` of the frame. Nothing is copied between the
  socket and the engine.
- The owned protocol structs stay for the sender.

### Stage 3: the frame layer hands out views

`Tunnel::accept` checks the header against the exchange graph, validates
the body as the view of that message and returns it. The owned
`Frame::decode` is no longer linked into the receive path of the
runtime. It stays for the client and for tests.

- The handlers in `rust/crates/runtime/src/tunnel/requests.rs` read
  fields from the view into the request they build.
- The mutation cap is checked while the list of mutations is validated.
- A long-lived exchange holds domain values, not views. A view kept past
  its handler pins the whole frame.

### Stage 4: the write path

`engine::Operation.changes` becomes the validated mutations of the
frame. The `Delta` of a write holds one form for every author:

- `value` and `before` of an item are views. `before` is a view of the
  bytes read from the store, where it is an owned decode in
  `Engine::previous` now.
- A write the engine authors is built as owned records, encoded once and
  indexed as trusted. It then takes the same path as a peer's write.
- The generator emits an `EntityView` beside `Entity`.
- ID assignment is an edit of the view, as `unassigned` already does it.
- A law that compares the versions before and after compares the encoded
  range of a field. The encoding is canonical, so equal bytes are equal
  values. The view needs an accessor for the raw range of a field.
- The reconstruction of a proposal (`restore` in
  `rust/crates/datamodel/src/authority.rs`) replaces IDs by edits. It
  decodes and encodes owned records now.

### Stage 5: the proposals the engine opens

The signed link, its key and its redemption read their entities through
views. `ProposedWrite::budgeted` and its callers go. The round-trip check
in `CopyKey::from_create` goes, because the bytes received are the bytes
kept.

### Stage 6: answers of workers

A log result, a compressed log result, a metrics result and an output
chunk are validated and forwarded as their bytes. A query of several
nodes merges by reading the views. Where the primary computes on an
answer, such as merging metrics series, it builds a type of its own
whose size follows from its output.

### Stage 7: remove the decode budget

Remove it only when no owned decode of peer bytes is left.

- `codec::budget`, its six charge sites and the wrapper in `Wire::read`.
- `DECODE_FACTOR`, `DECODE_FLOOR` and `decode_budget` in the framing.
- The `built` argument of the queue admission. An opening reserves the
  larger of its message length and the minimum charge. The pools keep
  their sizes.
- The budget tests in the codec, datamodel, runtime and engine crates.

### Stage 8: owned conversions of stored state

About 53 calls of `to_owned_record()` remain in the engine, runtime and
projection crates. They read trusted bytes, so the budget never covered
them. The rule for each: owned is for authoring. A read that inspects a
record uses the view. A step that builds the next version of a record by
changing many fields may keep the owned record. Convert every one on the
write path and in projection output first.

The same rule covers the checks of an event that decode the visible part
of a mutation into an owned record, such as those of the recovery
copies in a write. They inspect, so they read the view.

## Out of scope

- The client, the worker's decoding of what the primary sends, the
  history rewrite and the migration tool keep owned decoding.
- Canonical patches stay as the
  [views note](encoded-entity-views.md#before-enabling-patches) leaves them.
- The request limiter still charges a write its message length.
- `backend/` and `frontend/` are not touched.

## Constraints

- **No change of a wire or stored form**, except the reason of the
  refusal if the owner picks a new one. A view reads the same canonical
  bytes. No history rewrite and no block log format version are needed.
- **Generators.** Regenerate with the scripts in
  `rust/crates/datamodel/`. Do not run `datamodel/laws_generate.sh`,
  which writes the tables of the Go implementation.
- **Style.** Follow the [coding style](../engineering/coding-style.md):
  no added comments except for a pitfall, one check where it decides.
- **VM suite.** Run it on the owner's word, not as part of each stage.

## Checks

- **Agreement.** For every record with a view, validation and the owned
  decoder accept the same bytes.
- **Allocation.** Under a counting allocator, the application thread
  allocates no more than the frame length plus a constant for each of
  these: a full write of the smallest mutations, an 8 MiB log result of
  empty records, a metrics result of gaps.
- **Behaviour.** The integration tests of the engine and the runtime
  pass unchanged, apart from those that assert a budget.
- **Measurements.** Run the two benchmarks of the
  [views note](../engineering/encoded-entity-views.md#initial-view-measurements)
  before stage 2 and after stage 7. Add one for the admission of a write
  from its frame and one for a forwarded log result. Record the dated
  results in that note.

## Documents to update

- [Primary networking](../engineering/primary-networking.md): the decode
  budget under limits and lifecycle, the queued openings and the list of
  admission limits.
- [Encoded entity views](../engineering/encoded-entity-views.md): where
  owned records remain. It says full decodes remain subject to the
  allocation budget, which holds only inside a frame.
- [Runtime resource limits](runtime-resource-limits.md): the write size
  and decode budget entries.
- The READMEs of the protocol, runtime and engine crates.
- [The views note](encoded-entity-views.md): remove what this sprint
  completes.

The [audit of the Rust implementation](../security-reviews/rust-audit-2026-12-18/report.html)
needs no change. Its finding on decoded size was removed when the budget
was built, and it lists no control by that name.

## Decisions for the owner

- **The reason of the refusal.** The proposal is a new value of
  `MalformedReason` for too many mutations. A client of an older release
  does not know the value, so this is a change of the protocol and bumps
  the cluster protocol version. The alternative with no wire change is
  to answer with the existing `Body` reason, which is less precise.
- **How the trusted index is restricted** in stage 1: by visibility, or
  by a name that marks the call and a test that lists the allowed sites.
- **Whether an operation needs an override**, once the largest
  legitimate writes are measured.

## Open points

- A before-image is one encoded copy of each entity that an update or
  delete names. With the cap that is at most 4,096 entities for a write.
- Engine time for one write of 4,096 mutations is not measured. Measure
  it with the admission benchmark.
- The estimate that the largest write costs the engine tens of MiB today
  is not measured either. The cap makes it moot.
