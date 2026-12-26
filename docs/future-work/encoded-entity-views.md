# Encoded entity views and patch storage

[Generated views and the first measurements](../engineering/encoded-entity-views.md)
cover engine reads, indexing, validation, projection and edits. The
[canonical patch encoding](../../spec/index.html#canonical-entity-patches)
has a [Rust implementation](../../rust/crates/datamodel/src/patch.rs)
and conformance vectors. Proposals and blocks still carry complete values.
Block format 5 rejects the reserved patch tag.

## Further measurements

- Measure per-node memory with many active projections and subscriptions
  on the [cluster simulator](cluster-simulator.md). Include peak memory
  during admission and replay, and the cost of rebuilding indexes.
- Profile the remaining owned conversions, especially whole-record
  transition checks, replay and repeated reads in a single operation.
  Full validation of a small status was slower than an owned decode in
  the first measurement.
- A write of mutations without an entity reads
  [slower through views](../engineering/encoded-entity-views.md#measurements-of-24-december-2026)
  than through owned records, at 1.7 times after the count and the
  header of a mutation stopped building views. What remains is the
  validation pass before the read. Closing it takes a read that
  validates each mutation as it builds its change.

## Before enabling patches

The first candidate is an update in a Reported-only write. A reader needs
the exact preceding entity version. A new block format would have to
define base availability for replay, compaction, retention and random
access, along with the rule for choosing the physical representation.

Core subscribers receive complete mixed writes, including their Reported
mutations. Restricting patches to Reported-only writes keeps redacted
delivery independent of earlier Reported versions. Extending patches to
Core or mixed writes requires a way to supply the commitments for all
mutations without replaying the missing history for every request.

Compare complete and patch bodies with and without compression on
representative histories. Include append and replay cost, retained bases,
transfer size and any extra commitments. The full reconstructed document
remains the input to the existing state, history and proof rules.
