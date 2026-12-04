# Primary node identity and the genesis block

Planning note from 2026-12-03. The target it stated was built the same day and is described in [api.md](../engineering/api.md#the-author-of-a-write): the `machine.id` file, `pq.CreateCluster` and the genesis block it writes, `state.Open(dbPath, machineID)`, and the report of the primary's node at each start. This note keeps what is not built and what is not decided.

## What was decided on 2026-12-03

Stated by the user:

- **`machine.id` is written once for an existing cluster.** The release that brings the change writes the file at its first start, from the node that has the primary role. The release after it does not. A node installed from that release on always has the file.
- **Every cluster has one primary.** No check is made for a database with more than one node of the primary role. A later phase of work on the control stream and epochs addresses it.
- **The default space domain policy is in the genesis.** The step that created it at a start when it was missing is removed.

Agreed in the note:

- **The genesis holds the node, and the installer's other writes follow through the engine.** Writing the keyslots, the PKI secrets and the settings into block 1 would need a second form of each of those writes, one that returns mutations.
- **Identity comes from a file, not from trying `machine.key` against the keyslots.** A file is the simpler lookup and keeps identity apart from unlocking.
- **The root key authors the genesis.** Block 1 is written before `RotateRootKey` makes the key. While an author is a label this has no consequence. If writes are signed later, the installer makes the root key first and signs block 1 with it.

## Not built

- **The removal of the one-time write.** `primarybootstrap.MachineID` writes a missing `machine.id` in the release that follows v0.0.640. The release after it reads the file and fails when it is missing. `pq.PrimaryNodeIdentifier` then has one caller, the restore.
- **The built-ins a start still writes.** `nodeaccesspolicies.EnsureBuiltins` and `authz.Open` bring the built-in node access policies, grant templates and grants to the definition of the release at each start, and create one that is missing. `deployments.EnsureSystem` and `EnsureNetproxy` create the system deployment and the netproxy deployment of a node when one is missing. The genesis holds the built-in node access policies, so the create branch of `EnsureBuiltins` runs for no cluster. Whether these writes become part of the genesis and of a migration for each release is not decided.
- **The genesis of an existing cluster** stays authored by node 0. History is not rewritten.

## Relation to the control stream

The replication plan ([primary-replication-and-acceptance-rule.md](primary-replication-and-acceptance-rule.md)) names the leader of a shard in a control entry signed by the elector or the cluster admin. That entry would be the formal answer to "which node is the primary in this epoch". With one primary, `machine.id` answers "which node is this machine", and the genesis guarantees that the node exists.

## Open points

- **Unlocking in `Open`.** `state.Open` could also hand the unlocked secrets master key to `secrets.Open`, so the secrets manager no longer unlocks on its own. Not decided.
- **Worker identity.** Workers keep their identity in the enrolled TLS files under `/var/lib/opendeploy/tls/`. Whether `machine.id` becomes the one form for every node is not decided.
- **The certificate's CN.** `machine.id` is the source of the identifier and the CN of the primary's certificate is a TLS concern. Nothing compares the two.
