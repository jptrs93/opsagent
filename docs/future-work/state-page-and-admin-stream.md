# State page and the admin stream

What is left of a planning note from 2026-12-04. The State page is built:
a cluster admin sees the head of the write log and a bar for each entity
table, split by class. The built page is in
[frontend.md](../engineering/frontend.md#the-state-page). The count leaves,
the scope rule and the block frame of every block are in
[api.md](../engineering/api.md#state-trees), and the classes in
[api.md](../engineering/api.md#the-write-log).

This note keeps the decisions with their standing, what is not built, and
the open points.

## Decisions

A row marked Stated by the user or Agreed was decided in the discussion. A
row marked Chosen by the assistant was built without a confirmation.

| Topic | Standing |
|---|---|
| A page named State, shown to a cluster admin alone | Stated by the user |
| The page is a nice to have: information that is awkward to send is left off it | Stated by the user |
| Header cards: the block, the last block, the `write_seq` of each stream | Stated by the user |
| Two tabs: the breakdown, and the Replication tab moved from the Nodes page. No backup card in the header | Stated by the user on 2026-12-04. The name Breakdown was chosen by the assistant from the three the user offered |
| A card with the size of the uncompressed blocks, kept as materialised state and sent in the block frame | Stated by the user on 2026-12-04. The table `log_size`, the measure of a database with no row at its open (removed after v0.0.644, the last release a database without the row could reach), the size as records of a block file and the field for a cluster admin alone were chosen by the assistant |
| A checkbox, on at first, that hides `system_config`, `nix_store_resets`, `acme_issuance_attempts`, the invites, the recoveries and the directories from the core tree | Stated by the user on 2026-12-04. The label Hide minor tables was chosen by the assistant |
| No hash, no mutation count and no blocks per minute on the page | Stated by the user |
| A bar for each entity table, no tree chart, no map, no inspector | Stated by the user |
| A versioned entity and its versions as a pair, ordered by the larger of the two | Stated by the user |
| A status and the statuses before it as one bar | Stated by the user |
| A status is a version of the statuses of its instance or its node, stated by the node | Agreed |
| Bars split by what is reconciling, under the name reconciling | Stated by the user |
| A checkbox for each tree, the scale, and the menu All state, All non deleted, Reconciling only | Stated by the user |
| The page reads the state stream. No poll, no Follow, no Refresh | Stated by the user |
| A cluster admin receives the block frame of every block, with both frames. No admin object on the message | Agreed |
| The `write_seq` of each stream is read from the seal of the block of a frame (`BlockFrame.block`, a `BlockMeta`), and a frame states none | Chosen by the assistant on 2026-12-07 with the time of a block ([event-log-storage.md](event-log-storage.md#the-time-of-a-block)). Until then each frame stated its `write_seq`, as agreed |
| A count for each entity type at the root of each tree, by class, in place of descriptors on branches | Agreed |
| The counts are part of the type of a tree, and the classes and the prune rules are part of the protocol | Agreed |
| A scope rule gives the counts to a cluster admin alone | Agreed |
| A count leaf typed for its entity type, with the fields `total`, `reconciling`, `deleted`, `pruned` and those the type needs (`evicted`, `finalised`) | Stated by the user |
| What the fields leave of the total is not stated. The reader computes it and names it by the type: history for the versions of a deployment, unreferenced for a value and its versions, disabled for the grants, unused for the grant templates | Stated by the user |
| A value and a version of one are reconciling while pinned. The latest version of a value is unreferenced when nothing pins it | Stated by the user |
| The page draws `pruned` with `deleted` | Stated by the user |
| What was pruned is kept in a small table that the transaction of a prune adds to, filled for this release by a replay of the log and read at a start | Stated by the user |
| The data model of the counts (`datamodel/materialised/`) | Agreed |
| `latest` as the field of the statuses, with history as their leftover | Chosen by the assistant |
| `ReconcilingEntityCounts` for the types that are reconciled against whole, and for the grants and the grant templates | Chosen by the assistant |
| One table `pruned_counts(entity_type, entities, versions)`, read again by the fold after a block that pruned | Chosen by the assistant |
| A version of a value is pinned by a deployment version that is reconciling or by the cluster settings, and not by a version that is history | Chosen by the assistant |
| The leaves at `counts / <entity type>`, tag 6 of the core tree and tag 7 of the reported tree | Chosen by the assistant |
| The other counts held in memory by `state.Trees`, counted from the tables at a start | Chosen by the assistant |
| An instance of a deleted deployment that is not final and the version it runs are reconciling, and its latest status is `latest` | Chosen by the assistant |
| The Entities and Reconciling cards, State last in the Cluster group, the last checked tree that cannot be cleared | Chosen by the assistant |
| The follower keeps the last block that changed each entity type from the frames, for the flash and the hover | Chosen by the assistant |

## Not built

- **The descriptors of the first form of this note.** The descriptor of
  the deployments of a space with its deleted totals, the statuses of a
  deployment, the sessions of each user, and a count where no viewer takes
  the elements. The root counts give all of them to a cluster admin. A
  viewer who is not a cluster admin has none of them.

## Open points

- Whether the classes match the prune rules the user has in mind, the
  classes of a status first. A rule that keeps the last N statuses of an
  instance, or the statuses of the last N days, needs a class the present
  list does not have.
- Whether a pin of a deployment version of the class `history` should keep
  a value version `current`. It does not today, so a rule that prunes by
  `history` would remove a version that an old deployment version names,
  and a rollback to that deployment version would name a version that is
  gone.
- The pins cost memory in proportion to the deployments and their
  references: about 680 MB for 500,000 deployments with 20 references each
  in a measurement with almost no shared values. Dropping the list of each
  holder and reading the old pins from the leaves the tree holds would
  save about a quarter of it.
- Whether the current statuses are part of what is reconciling. The
  scheduler reads them, and no projection carries them.
- A count of a deployment reads every instance the deployment had
  (`pq.DeploymentTallies`), on each write to the deployment or to one of
  its instances. It grows until a rule prunes instances.
- A cluster admin is sent a message for every block. On a cluster with many
  status reports that is many small messages for each admin connection.
  A rate limit on the frames that hold no change is not built.
