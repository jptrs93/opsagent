# Control replay

This crate verifies the [control sequence](../../../spec/index.html#control-sequence):
the decisions of a cluster about its own authority. It reads the entities
of the [control module](../../../datamodel/control/) and no operational
entity. It depends on `datamodel` and `sha2`. The caller passes the
signature verifier, so the browser core can use it.

The [engine](../engine/README.md) keeps the verified position, applies a
decision as `System.ApplyControl`, derives its effects on operational
entities and checks `resume_from` against its head block. For that,
`transition` states what a decision changed, and `resume_from` gives the
last block of the leadership epoch that a decision ends. It is present
exactly when the decision updates `LeaderAssignment`, which opens the
next epoch. `Decision` builds the changes of a decision from a state and
`Founding` those of a founding decision. The queries (`leader`,
`leadership_epoch`, `standbys`, `entitlement`, `may_hold`,
`custody_recipient`, `guard_recipient` and the others of
[`src/query.rs`](src/query.rs)) read a state.
[`src/law.rs`](src/law.rs) names the laws of the core entity
`ControlWrite` from `datamodel::laws`.

## What it verifies

| Function | What it checks |
| --- | --- |
| `genesis`, `genesis_pinned` | The first decision against the empty state, where it creates every singleton. The head that results is the cluster ID. |
| `prepare` | The changes of the next decision without signatures. Returns the state that results and the head to sign. |
| `accept` | The next decision with its signatures. Returns the next position. |
| `sequence::verify`, `sequence::receive` | Check a received sequence from genesis or a pinned checkpoint, compare overlaps with stored writes and verify the suffix. |
| `checkpoint`, `resume` | A position as a `ControlCheckpoint`, and the position of a checkpoint whose digest the participant pinned. |

The caller knows the founding decision by its position, `control_seq` 1.
Nothing in `ControlChanges` marks it.

`accept` checks in this order:

1. The stated `control_seq` is the next one. Otherwise the decision is
   `Error::Stale` and the proposer prepares it again on the current head.
2. The laws of `ControlWrite` over its signatures.
3. The value laws of `ControlChanges` and of each mutation and body.
4. Each mutation in order: allocation, live target, next version, a real
   change, the fixed principal of a grant or entitlement, the fixed nonce
   of `ClusterIdentity` and a `resume_from` in `LeaderAssignment`.
5. The laws of `LeaderAssignment`: it advances exactly when the leader or
   the signing key of the leader changes.
6. The entity laws and the state laws of the result.
7. The history constraints.
8. The authority of the signatures against the **preceding** state: the
   root threshold, with the incoming root where root signing changes, or
   one grantee whose permissions cover the whole decision.

A refusal is `Error::Law` with a law constant of `datamodel::laws`,
`Error::Access` with an access law of `ControlWrite`, or `Error::Stale`.

`resume` checks every law of the checkpoint value after its digest,
including the laws that replay keeps by construction: the order of each
list and the bounds of the allocation counters.

## Collecting signatures

The signers of a decision sign one after the other. Two functions say
what a prepared decision takes before `accept` holds.

| Function | What it says |
| --- | --- |
| `changes_root` | Whether the decision changes root signing, so that the incoming root signs it too. |
| `outstanding` | An `Outstanding` for the signatures the decision has: the count the preceding root still lacks and its signers that have not signed, the same for the incoming root, and the grantees whose permissions cover the whole decision. |

`outstanding` counts signatures by role and signer and verifies none. A
decision with the signature of a grantee lacks nothing. `grantees` is
empty once the decision has a signature, because a grantee signs alone.

## Digests

`H` is SHA-256 over the concatenation of its parts. `enc` is the
[canonical encoding](../../../spec/index.html#canonical-encoding).

| Digest | Bytes hashed, in order |
| --- | --- |
| `state_hash` | `"OpenDeploy/control-state/v1"` (27 bytes), `enc(ControlState)` |
| `control_head` | `"OpenDeploy/control/v2"` (21 bytes), the preceding head (32 bytes), `control_seq` as a big-endian `u32` (4 bytes), `enc(ControlChanges)`, `state_hash` (32 bytes) |
| `checkpoint_digest` | `"OpenDeploy/control-checkpoint/v1"` (32 bytes), `enc(ControlCheckpoint)` |
| `root_bundle_digest` | `"OpenDeploy/root-bundle/v2"` (25 bytes), `enc(RootBundle)` |
| `effects_commitment` | `"OpenDeploy/control-effects/v1"` (29 bytes), the count of mutations as a big-endian `u64` (8 bytes), the accepted hash of each mutation (32 bytes each) |

- The preceding head of sequence 1 is 32 zero bytes.
- `ControlChanges` holds the mutations, `effects` and `operation_id`. The
  state holds each live entity with its version and the allocation
  counters. The signatures are outside every digest.
- Every decision states the operation `Control.EntityWrites`
  (`0x00050001`), which permits any valid combination of mutations. A
  decision with another operation ID is refused.
- The founding nonce is in `ClusterIdentity`, so two clusters founded
  with the same members have different IDs.
- Every signature of a decision is over the 32 bytes of its
  `control_head`.

## History

`ControlHistory` holds what live entities cannot rebuild. Each list is
in increasing order: keys by scheme and then by key bytes, fingerprints
by bytes.

| List | A key or fingerprint enters it when |
| --- | --- |
| `seen_member_keys` | A decision results in a leader or standby with that signing key. |
| `retired_member_keys` | A decision replaces the key on its principal and the key is in `seen_member_keys`. |
| `retired_root_signers` | A signer of the root had the key before a decision and no signer has it afterwards. |
| `retired_ca_fingerprints` | A decision replaces the fingerprint of `ClusterIdentity`. |

- No leader or standby has a retired member key.
- A replacement key of a principal that is leader or standby afterwards
  is in no earlier `seen_member_keys`.
- No signer of the root has a retired root key.
- The fingerprint of `ClusterIdentity` is not a retired one.

Deleting a principal retires no member key. A new principal with the
same key can become a standby again.

## Test vectors

[`vectors/`](vectors/) holds a founding decision, a policy change and a
promotion, each as lines of a name and hexadecimal values:
`control_seq`, `previous`, `changes`, `state`, `state_hash`,
`control_head` and one `signature` line for each signer with its
principal ID, role, public key and signature. The keys are Ed25519 keys
from the seeds in [`src/tests/vectors.rs`](src/tests/vectors.rs).

```sh
cargo test -p control vectors
UPDATE_CONTROL_VECTORS=1 cargo test -p control vectors
```

The first command checks the files. The second writes them again.
