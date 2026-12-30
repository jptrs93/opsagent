# Reading canonical entity bytes in Rust

The [entity generator](../../rust/crates/datamodel/generate_entities.py)
emits both owned Rust records and [typed views](../../rust/crates/datamodel/src/views.rs)
from the same Bunait declarations. Both represent a complete value.
A view reads the fields a caller needs from the canonical encoding.
An owned record is for constructing a value.

## Validation and indexing

A borrowed view of external input starts with `DeploymentView::validate(bytes)`.
It validates the complete encoding, including nested records, field order,
scalar encodings, UTF-8, map ordering, union selection and agreement between
the two partitions. Entity laws, references and access checks still run
separately. The [block codec](../../rust/crates/datamodel/src/block_codec.rs)
validates the native split representation. The engine checks entity
values during admission and replay. A worker also checks the unredacted
bytes of its retained Core records when opening its local store.

For previously validated bytes, `Deployment::index(buffer)` keeps an
owned buffer and `DeploymentView::index_ref(bytes)` borrows a slice.
Both build a shallow index. These paths require trusted canonical bytes
because a field accessor assumes it can read the value without error.

An ordinary record holds one offset per declared field. An absent field
points to its insertion position. A split entity also holds the offsets
of the immediate fields of both partitions. Validation builds these
tables as it checks the fields. A trusted read indexes both partitions
up front, even when a caller reads only one. Calling `redacted()` or
`unredacted()` reuses the stored offsets. They are relative to the
partition payload, so the same code reads a partition on its own.

Deeper records index their own fields on access. The scheduler keeps the
scheduling view while reading placement and running state, then reuses
the container specification for upgrade strategy and resource checks.
Scalars are returned by value. Strings and byte sequences borrow the
buffer. Lists and maps iterate lazily in encoded order.

```rust
let deployment = DeploymentView::validate(bytes)?;
let visible = deployment.unredacted();
let space = visible.space_id();
let updated = deployment.with_unredacted(|edit| edit.volume_id(Some(17)))?;
```

An edit encodes replacement fields and copies unchanged ranges in tag
order into a new complete document. It checks shared partition structure
before returning a view of the result. The original stays valid.
Reconstructing a proposal after ID allocation uses this operation to
restore the unassigned key. These edits require no change to the log.

## Where the bytes live

The [engine](../../rust/crates/engine/README.md#read-state) keeps the
MatDB element's allocation and indexes its entity suffix. Clones share
that buffer. A retained deletion has metadata alone. The pending block
indexes each accepted version by its write and mutation positions.
A view that escapes the block gets its own copy of those bytes, so it
survives a commit or discard. An in-progress operation may still encode
an owned record to answer a lookup before acceptance.

### Views for reading, owned records for building

Use views for reading fields and owned records for building values.
The access checks, laws, scheduler, indexes, replay, verifier and
projections can share a check by passing views. Convert explicitly with
`to_owned_record()` when a caller needs the complete record, for example
in these cases.

- A step that changes several fields of a record and writes it back,
  as the certificate, session and control operators do. An edit of a
  few fields uses `with` on the view.
- A move, which rewrites the references of a dependency list, an
  ingress or a network policy.
- The result of a public method that returns an owned record.

These types are owned wherever they are used:

| Type | Reason |
| --- | --- |
| Permission rules after a grant is expanded | The expansion builds them from a template and its arguments |
| Control sequence records, the inventory and the effects of a decision | [Control replay](../../rust/crates/control/README.md) builds its state from owned records and derives the effects |
| `CustodialKey`, `CustodianPair`, `CustodianContribution` and `CustodialKeyRecovery` in a custody proof | The proof binds the complete records |
| The key of a link in `CopyKey` | It is a protocol type that a client builds when it creates the link |
| The desired state of a worker, and the deployments, instances, network policies and issuance attempts of the [replay](../../rust/crates/projection/src/node/topology/local.rs) that derives it | The replay places these records in the leaves that the reconciler works on |

The [store of the engine](../../rust/crates/engine/README.md#read-state)
has both forms of a lookup, such as `latest_view` to read and `latest`
to build the next version.

### The rows of the verifier

A core subscriber holds the unredacted partition of a split entity and
the whole of any other. `CoreView` is a view of either, by entity type,
and `CoreRecord` gives the view that belongs to a type. The
[verifier](../../rust/crates/engine/src/verifier.rs) holds its rows as
`CoreView`. `get::<Deployment>(id)` reads a live row and
`stated::<Deployment>(mutation)` validates the value of a mutation. It
passes both to the checks that the engine runs on its own state.

Each caller finds records in its own state. For example, the engine
looks up enabled node policies by ID, the verifier walks its live rows
and the viewer reuses the policies it read for the current scope. All
three pass the node's unredacted view and an iterator of policy views
to [`can_run`](../../rust/crates/engine/src/policies.rs). A rule that
needs a lookup, such as the space of a network policy's deployment
peer, takes a function that performs that lookup.

The writer calls `EntityView::core()` to get the same view over the
original buffer, reusing its field offsets. A reported entity has no
core row. The [write permission checks](../../rust/crates/engine/src/permissions/writes.rs)
take the saved and proposed core views. Only a create takes its scope
from the proposed record. The writer compares private node profiles
directly and the verifier compares the commitments that cover them.

The [control inventory](../../rust/crates/engine/src/control/effects.rs)
reads the live IDs and versions in order from either store. It copies
the public records needed to derive effects. A trust upgrade also needs
the signing keys still in use and the IDs and versions of live instance
sessions.

`CoreValue` is the owned counterpart for an entity that this process
writes. The [check of the effects](../../rust/crates/engine/src/control/effects.rs)
of a control decision encodes each derived entity and compares it with
the bytes of the mutation.

## What a peer sends

The [protocol generator](../../rust/crates/protocol/generate.py) emits a
view for every message that a peer of the primary sends, and for the
records of a proposal and of a block inside one. The
[tunnel](../../rust/crates/runtime/src/tunnel.rs) validates a message
once and reads it through that view. See
[limits and lifecycle](primary-networking.md#limits-and-lifecycle).
Validation accepts the bytes that the owned decoder accepts, and only
canonical bytes. The [agreement test](../../rust/crates/datamodel/src/views.rs)
checks both for every record with a view.

A change of a write is its mutation header and a view of its entity
over the bytes of the frame. The engine assigns identifiers and
versions by editing those bytes. A view edit takes an owned value, a
nested view, an iterator of items or the encoded lists of other views
for a field, so a law or a merge builds the next record without an
owned copy of the last. The frame lives until the engine has run the
write. The plaintext of a secret in a write lives as long.

The primary sends the answer of a worker on to the user as the bytes it
validated. No owned decode runs on bytes from a peer. The client, the
worker's read of what the primary sends, the history rewrite and the
migration tool decode owned records.

## Partition indexing

In a local release build on Apple silicon, an indexed deployment view
grew from 32 to 112 bytes. An instance status grew to 88 bytes and a node
to 136 bytes. The tables live inside the view and require no heap
allocation. The canonical bytes and the MatDB and block formats are
unchanged.

The following medians compare eight paired runs on a 1,536-byte
deployment with 32 environment variables and 32 secret references.

| Operation | Partition indexed on access | Partition indexed with root |
| --- | ---: | ---: |
| Index trusted bytes and read the space ID | 49 ns | 52 ns |
| Read the space ID from an indexed root | 43 ns | 3 ns |
| Read the memory request from an indexed root | 126 ns | 93 ns |
| Read the memory request from a retained resources view | 6 ns | 5 ns |

The [engine workload](#initial-view-measurements) changed little in 24
paired runs. Median write time went from 27.60 to 27.46 ms and replay
from 20.57 to 20.20 ms. The main saving is repeated access to an
already indexed entity.

## Initial view measurements

These measurements predate the change to partition indexing. The
[record benchmark](../../rust/crates/datamodel/tests/views.rs) runs
100,000 iterations per case. The read paths return a timestamp or
space ID. The indexed path includes copying the fixture into a fresh
buffer to stand in for a store read. The edit changes the volume ID
and produces a complete canonical deployment.

| Operation | Owned decode | Validated view | Trusted index |
| --- | ---: | ---: | ---: |
| Read 109-byte instance status | 182 ns | 244 ns | 66 ns |
| Read 1,278-byte deployment | 4,026 ns | 1,366 ns | 96 ns |
| Edit deployment | 8,402 ns | 1,997 ns | — |

A separate counting allocator run measured 4 and 79 allocations for
the two owned reads, zero for both validated reads and two for each
indexed read including the fixture copy. The deployment edit fell from
265 allocations to 11. Full validation took longer on the small status
record even with the allocation saving.

The [engine benchmark](../../rust/crates/engine/src/integration/view_benchmark.rs)
writes 200 blocks with 25 status mutations and one deployment update
each. It encodes the blocks, replays them into a fresh MatDB file and
checks the final seal. These are medians of 12 paired runs with alternating
order after a warm-up. Both builds ran the same fixture.

| Measurement | Before views | With views |
| --- | ---: | ---: |
| Write and encode | 31.62 ms | 29.44 ms |
| Replay | 23.95 ms | 21.83 ms |
| Peak process resident memory | 9.95 MiB | 10.27 MiB |

The workload uses the engine's fixture admission path and an in-memory
log. It excludes client authentication, network traffic and durable log
I/O. The peak includes the test process, the retained log and the replay
store. This run shows no reduction in peak process memory.

Both timing benchmarks run from `rust/`.

```sh
cargo test --release -p datamodel --test views measure_entity_reads_and_edits -- --ignored --nocapture
cargo test --release -p engine --lib measure_status_and_deployment_blocks -- --ignored --nocapture
```

## Measurements of 24 December 2026

These ran in a local release build on Apple silicon, after the frame
layer, the write path and the forwarded answers moved to views. The
record benchmark is the one above.

| Operation | Owned decode | Validated view | Trusted index |
| --- | ---: | ---: | ---: |
| Read 109-byte instance status | 240 ns | 190 ns | 56 ns |
| Read 1,278-byte deployment | 3,908 ns | 1,280 ns | 85 ns |
| Edit deployment | 8,311 ns | 1,921 ns | — |

The same benchmark measured 234, 174 and 66 ns for the status and
3,961, 1,295 and 95 ns for the deployment before the change. The
differences are within the variation between runs.

The engine benchmark above took 40.92 ms to write and 23.90 ms to
replay in one run before the change. After it, the first run took 41.17
and 23.58 ms, and two further runs 30.35 and 21.40 ms, and 29.78 and
21.28 ms. These are single runs, not paired medians.

The [tunnel benchmark](../../rust/crates/runtime/src/tunnel.rs) reads a
write from its frame into the operation that the engine runs. The
owned path decodes the frame, types its mutations and encodes each
entity into a change, as the tunnel did before. Each figure is the
median of three runs.

| Frame | Owned path | Views |
| --- | ---: | ---: |
| Write of 4,096 deletes, 49,066 bytes | 233 us | 516 us |
| Write of 4,096 status creates, 143,147 bytes | 1,375 us | 1,142 us |
| Log answer of 40,000 records, 7.2 MB, sent on to the user | 11,996 us | 1,473 us |

A write of mutations without an entity reads slower through views. The
tunnel validates the list of mutations and then reads it again to build
the changes, where the owned decoder passes over it once. At the time
of the table it also counted the list by indexing each mutation and
built a view of each header. It now counts by the length prefix of each
item and decodes the header straight from the bytes of the mutation.
A later run on a machine under load took 619 us for the write of
deletes through views and 365 us on the owned path, so the ratio fell
from 2.2 to 1.7. The validation pass is about a quarter of what
remains.

Under a counting allocator the thread that reads the write of deletes
asked for 753,828 bytes: the frame, and 184 bytes for each change. The
thread that reads an 8 MiB log answer of empty records and sends it on
asked for 1,998 bytes above the frame length. The same for a metrics
answer of a million gaps took 2,351 bytes above its 1,000,043.

```sh
cargo test --release -p runtime --lib measure_the_read_of_a_write -- --ignored --nocapture
cargo test -p runtime --lib what_a_peer_sends
```

[Remaining work](../future-work/encoded-entity-views.md) covers larger
workloads and the conditions for adopting a patch representation.
