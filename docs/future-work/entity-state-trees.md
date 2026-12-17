# Visibility and verification of scoped views

See [cluster state](../../user-docs/src/routes/design/cluster-state/+page.svelte),
[viewer frames](../../datamodel/wire/block_frame.dm) and
[projection implementation](../../rust/crates/projection/README.md).

## Proofs for a scoped reader

### What a user learns outside its scope

Current browser frames carry no sibling hashes. A future proof exposing
neighbouring hashes could reveal the existence and shape of other branches,
when they changed and guesses about low-entropy values. Revisit the
disclosure and whether to salt leaves before sending such proofs.
Tenants have separate trees.

### Hashes for a holder of a part

The base design assigns verification to a holder of the full state.
A scoped consumer receives its own projection and changes. Whether
browsers should verify partial state remains open. See
[verifier nodes](signed-writes-and-verification.md#verifier-nodes).

## Open design questions

### Checking split entities

For a split record, [redacted core](../../datamodel/wire/core_stream.dm)
carries the unredacted partition and an ordered list of `commitments`
starting with the digest of the redacted partition. A viewer sees secret
metadata. A release uses a separate exchange. Identify the additional
commitments a scoped reader would need to check omitted fields without
disclosing credentials or inventories.

### Visibility through a relation

Node visibility can follow a space's node access policy. Network
policy visibility can follow a peer in another space. Node status
follows the node. Evaluate enumerating each path, deriving groups for
these relations or changing where the policy lives. Rust computes a
delegated agent's scope separately using the delegation rules.

### Where a scope is held

The leader currently computes viewer scope. A scope in a derived tree
could let a recipient check what it is owed. Decide how to represent
scope if verification is required, and whether a change sends the whole
scope again or just newly visible paths.

### Lists and descriptors

- Decide whether the list and its descriptor should be one structure,
  and whether a descriptor should support reading an element and appending
  one. Specify how reads and writes identify list elements by path.
- Define bounded reads for deployment history, individual elements and
  node status history. Decide whether deployment lists need a smaller
  representation, including which author and time fields to show.
- Decide whether a space needs a permission-aware deployment count,
  including deleted deployments.
- Define retention by age or count for statuses and versions. Decide
  whether plain values and assets should survive deletion in history.
  Deleting a secret from current tables leaves sealed bytes in the log.
  See the [limits of key retirement](../engineering/secrets.md#membership-and-recovery).
