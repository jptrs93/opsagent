# The write log as blocks in SQLite

A plan from 2026-12-02, built the same day and kept for the reasoning. It
moves the write log of the primary to the shape of
`datamodel/block_log_proposed/block.dm`, with SQLite kept as the store and
signatures left out. The goal was stated by the user: the log can be read
back as the stream of blocks, and as the events of one stream alone, and the
history that exists is rewritten into the same shape.

The log was built in two passes that day. The first was a storage format 6 on
top of a format 5 that held the state trees. Neither format was released. The
second pass redid both as one storage format, format 5, converted in one step
from format 4, which v0.0.638 writes. This note states the log as the second
pass left it.

The design it serves is in [event-log-storage.md](event-log-storage.md).
What is built is described in
[api.md](../engineering/api.md#the-write-log), with the conversion under
[Format version](../engineering/api.md#format-version).

## Standing

| Point | Standing |
|---|---|
| The goal, SQLite kept, signatures left out, history rewritten | Stated by the user on 2026-12-02 |
| A table of events for each stream | Suggested by the user on 2026-12-02 |
| Sessions are part of core, so an event carries a signature and no certificate | Decided by the user on 2026-12-02 |
| The session in core becomes the write session, and a sign-in creates a read session outside core | Agreed by the user on 2026-12-03 as the final form. Not built, and nothing here changes for it now |
| Everything in [Agreed for the second pass](#agreed-for-the-second-pass) | Agreed by the user on 2026-12-02 |
| Everything in [Choices made while building](#choices-made-while-building) | Mine. Not discussed |
| The conversion on a copy of a live database | An early build of the conversion ran on a copy of the flippingcopilot primary on 2026-12-02. See [Checks](#checks) |

## The log of v0.0.638

What the conversion reads, as storage format 4 holds it.

- One global sequence. `write_events (seq, time, actor)` and
  `write_event_mutations (seq, idx, entity_type, entity_id, op, payload,
  version, source_id)`, with the sequence in the `global_seq` table. The
  first write of a database was sequence 0.
- One write event held mutations of any stream.
- The author of an event was one integer: a user id, the negative of a user
  id for an agent, and 0 for the primary, for a node's report and for a root
  session alike. No event named a session.
- A version was logged for a deployment alone.
- An entity row stated its write in up to four columns: `seq`, `event_time`,
  `author` and `created_time`.
- Statements in six files of `pq` read `write_event_mutations` directly
  (`deployments.go`, `instances.go`, `instance_status.go`, `nodes.go`,
  `node_status.go` and `space_domain_policies.go`), beside the functions of
  `pq/write_events.go` and the rebuild of the tables.

## Sessions are part of core

The user decided this on 2026-12-02, after the sizes below. The reasoning as
stated: with sessions in core an event needs the author's signature and no
certificate, because every holder of core, a distributor included, holds the
sessions themselves.

What follows from it:

- There are two streams: core and reported. The entity types of the user
  session and the agent session are core types.
- The certificate of a session key is removed from the event, and the
  sessions stream from the block and the seal
  (`datamodel/block_log_proposed/block.dm`).
- The session entities are in the core module of the data model
  (`datamodel/core/user_session.dm`, `agent_session.dm`), and the session
  state tree is a branch of the core tree (`sessions` in
  `datamodel/state_trees/core_state_tree.dm`).
- In the code the session tree is merged into the core tree: `sessions /
  <user>` and `unowned_sessions` under core, and tree number 3 reserved. The
  follower in the browser needed no change, since it keys a leaf by its tree
  and path and reads the type from the leaf.
- The `unowned_sessions` branch held the root sessions of the master
  password, which named no user. It was interim (see
  [Agreed for the second pass](#agreed-for-the-second-pass)) and was removed
  on 2026-12-03, when the root key took the place of the master password
  and a link stopped being a session (see
  [user-invites-approval-and-recovery.md](user-invites-approval-and-recovery.md)).
  The conversion to format 5 leaves the root and link sessions of history
  out of the log, writes every user as active, and writes the settings
  without the hash of the master password.

What it costs, as weighed before the decision:

- Session rows are in the history every standby, verifier and backup holds,
  and core is the stream kept longest. In a stream of their own they could
  be pruned as a prefix once the sessions had ended.
- A session that never writes still changes the core state tree twice, at
  its start and at its end.

Not designed: a session entity does not hold a public key yet, and what a
holder of core does about a session that had ended or was revoked when it
wrote is the fold of core, which reads the session.

Agreed by the user on 2026-12-03: the decision stands for the session that
signs, and a sign-in leaves core. A sign-in creates a read session outside
core, and the first write steps up and creates a write session in core,
which holds the key. The second cost above then goes: a session that never
writes changes no core state. It is not built, and the tables and the code
stay as they are until signatures are built. See
[Read sessions and write sessions](user-signed-mutations-and-two-key-secrets.md#read-sessions-and-write-sessions).

Sizes for 50,000 users who each open 10 sessions a day for two years,
365 million sessions at 500,000 a day. They are estimates from the fields of
`UserSession` and the published sizes of the schemes.

| | Ed25519 | ML-DSA-44 | ML-DSA-65 |
|---|---|---|---|
| Public key | 32 B | 1,312 B | 1,952 B |
| Signature | 64 B | 2,420 B | 3,309 B |
| Certificate (a key and a signature), no longer needed | 96 B | 3.7 KB | 5.3 KB |
| A session create in the log, with its key and the user's signature | 0.4 KB | 4.0 KB | 5.6 KB |
| 365 million session creates | 145 GB | 1.5 TB | 2.0 TB |

## Tables

The log tables are in `pq/sql/schema_write_events.sql`. Each stream has a
pair of tables. The pair of the reported stream is `reported_write_events`
and `reported_write_event_mutations`, with the columns of the core pair.

```sql
CREATE TABLE blocks (
    block_seq          INTEGER PRIMARY KEY,
    epoch              INTEGER NOT NULL,
    core_write_seq     INTEGER NOT NULL,  -- the seal: the head of each stream after the block
    core_hash          BLOB    NOT NULL,
    reported_write_seq INTEGER NOT NULL,
    reported_hash      BLOB    NOT NULL
);

CREATE TABLE core_write_events (
    write_seq    INTEGER PRIMARY KEY,  -- the number of the event in its stream
    block_seq    INTEGER NOT NULL,
    time         INTEGER NOT NULL,     -- the leader's clock, epoch ms
    author_kind  INTEGER NOT NULL,     -- AuthorKind value
    author       INTEGER NOT NULL,     -- the id of the user or the node. 0 for the root key
    session_kind INTEGER NOT NULL,     -- 0 for a write made in no session / 1 user session / 2 agent session
    session_id   INTEGER NOT NULL,     -- 0 where the session is not recorded
    author_time  INTEGER NOT NULL      -- the author's clock, epoch ms
);
CREATE INDEX idx_core_write_events_block ON core_write_events (block_seq);

CREATE TABLE core_write_event_mutations (
    write_seq   INTEGER NOT NULL,
    idx         INTEGER NOT NULL,  -- the position of the mutation in its event
    entity_type INTEGER NOT NULL,  -- CoreEntityType value
    entity_id   INTEGER NOT NULL,
    kind        INTEGER NOT NULL,  -- MutationKind value: 1 create / 2 update / 3 delete / 5 clone
    version     INTEGER NOT NULL,  -- the version the write makes. 0 in the reported pair
    source_id   INTEGER NOT NULL,  -- a clone alone: the entity it is made from
    payload     BLOB,              -- encoded CoreEntity, NULL for a delete
    PRIMARY KEY (write_seq, idx)
);
CREATE INDEX idx_core_write_event_mutations_entity ON core_write_event_mutations (entity_type, entity_id, write_seq);
```

- The first block is 1 and the numbers have no gap. A fresh database holds
  block 1: the two spaces and the built-in node access policies, authored by
  node 0 (`seedWriteLogGenesis`).
- `epoch` is 1 in every block (`pq.Epoch`).
- An event is the mutations one author wrote to one stream in one operation.
  `idx` is the position of a mutation in its event.
- The stream of blocks is `blocks` in order, with the events of each stream
  joined on `block_seq` (`pq.Blocks`). A stream the block does not write has
  no row for it, and its head in the seal repeats the block before.
- One stream alone is its events table in order of `write_seq`
  (`pq.StreamBlocks`), with no read of the other stream's events.
- The last row of `blocks` is the position of the log (`pq.LastSeal`,
  `pq.LastBlockSeq`). There is no `global_seq` table.
- Rows of the log tables are never updated or deleted.
- The storage format is the one row of `format_version`. It is 5.

The hash of a stream is SHA-256 over three levels (`mutationHash`,
`eventHash` and `streamHash` in `pq/blocks.go`).

```text
mutation hash = H( H(header), H(body), H(signature) )
event hash    = H( header, the hash of each mutation )
stream hash   = H( the stream hash before the block, the number of the stream's
                   field in Block, block_seq, the hash of each event )
```

- A header is the encoding of its message, `MutationHeader` or `EventHeader`.
  The version of a mutation is in its header and so under the hash.
- A body is the payload as stored.
- No signature is built. The hash of the empty byte string stands in its
  place.
- The field number of a stream is one byte, 3 for core and 4 for reported,
  and `block_seq` is 8 bytes.
- A log with no block has a seal of 32 zero bytes for each stream
  (`pq.EmptySeal`).

The entity tables are materialised views of the log (`pq/materialise.go`).
Each holds the write of a row as one `metadata` column, the encoded
`WriteMetadata`.

How the log is written and read:

- `pq.BlockWriter` writes one block inside a transaction. `q.OpenBlock(last,
  seal)` starts the block after the one numbered `last`. `Begin(header)`
  names an author, the first mutation the author writes to a stream opens its
  event of that stream, and `End` closes its events. An author that applied
  nothing leaves no event. `Seal` writes the row of `blocks` and returns the
  `apigen.Block`. A block with no mutation is not sealed.
- `Apply` reduces each mutation into the entity tables as it appends it, and
  returns it as an `apigen.Applied`: the mutation as the log holds it, with
  the metadata the entity holds after it.
- The reducer (`reduction` in `pq/materialise.go`) counts the version of a
  core write that states none: 1, or the version before plus 1. It keeps a
  version that is stated. At the close of each event it runs the retention
  rules and removes a status whose instance or node is gone.
- `pq.RebuildFromLog` empties the entity tables and replays every block
  through the same reducer: the core events of a block and then its reported
  events, each closed as the writer closed it.
- `pq.VerifyLog` reads every block against its seal: the numbers of the
  blocks and of the events of each stream have no gap, each block holds an
  event, and the hash of each stream is the one the log gives.
- `pq.MetadataOf` reads the metadata of a live entity from its row, and
  `pq.LatestMutation` the newest logged mutation of an entity.

## Agreed for the second pass

Agreed by the user on 2026-12-02.

1. The conversion is one step on top of v0.0.638, in place of a layer on the
   unreleased formats 5 and 6.
2. Blocks are numbered from 1 with no gap.
3. The version a write makes is in the mutation header, inside the format and
   the hash. The reducer counts it for every core entity. The token of an API
   write stays the block number (`expected_block_seq`).
4. The readers of the old tables live only inside the conversion, and the
   conversion rebuilds the entity tables from the log.
5. The contract takes the names of the data model: `Block`, `StreamBlock`,
   `WriteEvent`, `EventHeader`, `Mutation`. `CoreWriteUpdate`, `EntityMeta`
   and `MaterialisedEntity` are deleted. `WriteMetadata` is the one metadata
   of an entity.
6. Every write names its author. The scheduler's rows are a second event of
   the block, authored by the primary's node. The writes of the first start,
   before the primary's node exists, are authored by node 0.
7. Publication and subscription are in units of blocks: one `state.Commit`
   for a block, and one `state.Subscribe`.
8. `seq` is `block_seq` on the wire, and a frame is the changes of one block.
9. A block can hold several write events, and the events of several
   operations. The one change needed to have that in production is the
   decision in `Block.shouldFinalise`. It is not turned on: a block is cut
   after every operation that wrote.
10. Four points stay apart from the data model:
    - The `unowned_sessions` branch of the core tree. It is interim, until a
      root key replaces the master password. (Removed on 2026-12-03.)
    - No state root and no signature, with the epoch fixed at 1.
    - The authors of history are derived by the conversion.
    - The `Append` kind is dropped from the model. Its number, 4, is
      reserved.

## Choices made while building

None of these was discussed. Each states what was chosen, why, and what it
leaves. A reason marked as read from the code is my reading of the code and
was not stated when the choice was made.

The first build of that day differed from the agreed points: it kept
`CoreWriteUpdate`, numbered `idx` across the block, put the scheduler's rows
in the event of the operation, derived the author of a new write from the
actor integer, stored no version in the header, held the logged deployment
versions in a `logged_version` column outside the format, and kept sequence 0
as block 0. The second pass removed these differences, and their rows are
not in the table.

### The format and the log

| Choice | Why | What it leaves |
|---|---|---|
| The metadata of an entity row is one `metadata` BLOB column that holds the encoded `WriteMetadata`, in place of a column for each field | Read from the code: a row then holds the message that a leaf, a `DeploymentRecord` and the wire hold, and `pq/meta.go` is the one place that maps it | No field of the metadata is a column. SQL does not filter, sort or index by the block, the time or the author of a row, and the conversion decodes each row to compare it |
| `created_time` stays a field of the built `WriteMetadata`. The `WriteMetadata` of the data model has none | Read from the code: the pages show when an entity was created, and the reducer carries the time from the row before a write | The built message differs from `datamodel/state_trees/write_metadata.dm` by this field. For a version of a deployment, a secret, a plain value or an asset it is the first write of the identity, so it is the same on every version |
| The number 5 is reused for the one format | The unreleased formats 5 and 6 never left the tree | A database written by a build of the tree between v0.0.638 and this change is not supported. One that states format 6 is refused as written by a newer release. One that states the earlier format 5 passes the format check and is not converted |
| The reducer closes at the end of each event, and not at the end of a block or of an operation | Read from the code: the log holds events and no boundary of an operation, and a replay runs the code of a live write, so the close is at a boundary both have | The retention rules run between the event of an operation and the event of the scheduler that follows it. A replay folds the core events of a block and then its reported events, which is not the order they were written in. The tests compare the tables after a replay with the tables the writes made |
| A write to the reported stream states version 0 | A status is a report of current state and carries the node's own clock (see [Idempotency](event-log-storage.md#idempotency)) | `authorship.version` of a reported entity is 0 |
| The header version of a secret, a plain value or an asset counts its writes. The value version keeps its place in the path of the leaf and in the `value_version` column | Read from the code: a rename or a move is a write of the entity and makes no new value (`nextValueVersion`), and a deployment refers to a value by its value version | A value has two numbers. `authorship.version` moves on a rename and the value version does not |
| A delete states the next version in its header | Read from the code: the reducer counts every core write by one rule | For a deployment the version that deletes is a row of `deployment_versions`. For every other entity the row is removed, and the version of the delete is in the log alone |
| `author_time` equals `time` | No author states a time yet (`Author.Header`) | |
| The stream hash is SHA-256, and a header is hashed as the encoding of its generated message | Carried over from the first build: it is cheap, and it fixes the encoding of a header | Nothing outside the database holds a hash |
| The log tables have no foreign keys | Read from the code: the row of a block is written at its seal, after the rows of its events | Nothing in the schema ties an event to a block or a mutation to an event. `pq.VerifyLog` and the readers check it |
| `session_kind` 0 means no session, and the two session columns are never NULL | No reason recorded | `session_kind` 2 with `session_id` 0 is the agent session of history that the old log did not record |
| `pq.VerifyLog` is not run at start | Carried over from the first build: it reads the whole log | The conversion and the tests run it |
| The view types of `pq` keep their names (`SecretEvent`, `PlainValueEvent`, `InstanceEvent` and the others) | No reason recorded | A type named an event is a row of an entity table and not an event of the log |

### The conversion

| Choice | Why | What it leaves |
|---|---|---|
| The derivation of the authors of history (see [The conversion of history](#the-conversion-of-history)), with agent session 0 for an agent's write | The old log holds one integer and names no session and no node | No history tells a root session from the primary, so a write of a root session is stated as the primary's node. An agent's write names a session that is no entity. A user's write names no session |
| The logged body of a historical mutation is kept byte for byte | Read from the code: the hash of a body is over the bytes as stored, and the check compares each body with the old log | A body of history is what an earlier release encoded |
| The old entity tables are kept under `format4_` names during the conversion, and dropped at its end | The check compares each rebuilt table with the table it replaced | The file holds both sets of tables until the end of the transaction |
| No `VACUUM` after the conversion | No reason recorded | The file grows: the copy of one live primary went from 5.9 MB to 8.8 MB. The free pages are reused |
| The fixture `pq/testdata/format4.sql` is checked in as SQL, generated by the code of v0.0.638 | The code that writes format 4 is not in the tree | The fixture is fixed. The tests change it with SQL for a gap in the sequences and an event with no mutation |
| `DeploymentRecord.metadata` is field 3, with cluster protocol 19 and a conversion of the worker database to format 3 | Field 2 was the former meta. A node on protocol 18 would read every assignment as version 0, and a worker's cached assignments hold the former meta | The conversion of a worker carries the version, the delete mark and the two times, and not the block: a converted record states block 0 until the primary sends the assignment again. `DeploymentRecord.AdoptFormerMeta` stays in `apigen` |

### Authors

Each rule is a choice. No reason is recorded for a rule beyond the statement
of who made the write.

| Write | Author |
|---|---|
| A write in a user's request | The user, in the session of the request: a user session, or an agent session for an agent (`apigen.Context.Author`) |
| A login | The user, with no session |
| The create of a user who follows an invite (since 2026-12-03, in place of the redemption of an enrol link) | The invite |
| The new credentials a recovery sets (since 2026-12-03) | The recovery |
| The create or the recovery of a cluster admin with the root key (since 2026-12-03, in place of a write in a root session), and the unlock of a restore by the installer | The root key, with no session |
| A node's report: the status of an instance that the node replicates to the primary, the node's self-report, the chunk sync, and the three ACME reports of a node (the posted challenge, ready, failure) | The node |
| What the primary does of its own accord: the scheduler, the sweeps, the connection status of a node, enrolment bookkeeping, the bookkeeping of an agent-session request, seeds, deadlines, internal secrets, the create of an ACME attempt, its failure at a deadline, and the registration of a certificate | The primary's node (`Engine.Self`) |

| Choice | Why | What it leaves |
|---|---|---|
| A write of the root key has no session | The data model allows a session on an event of a user alone. Until 2026-12-03 the write was made in a root session, which named no user; since then no root session exists | Every write of the root key has author 0 |
| `Engine.Self()` is the primary's node, and `learnSelf` reads it once the first start has written it | The primary's node does not exist in a fresh database | The genesis and the writes of the first start before that node are authored by node 0, which is no entity |
| `PrimaryNodeID` is the node with the lowest id that holds the primary role, whatever its status | No reason recorded | |
| `AttributionUserID` is removed, and so are the `Author` fields of the secret `Record` and `Meta` and of `PlainValueVersion` | The author is in the metadata | A reader takes the author from `metadata.authorship` |

### The engine

| Choice | Why | What it leaves |
|---|---|---|
| The state trees take the mutations at the close of an event | The trees read a deployment, a value and a status back from their rows, and the retention rules change those rows at the close | Inside an operation the trees are behind the tables until its events close. The node projection tree takes each mutation at `b.Apply` |
| An operation reads the engine's clock once, as `b.Now()` | The event of the operation and the event of the scheduler state the same time | |
| `cutAfter` is the test seam of the cut: a block is cut once it holds that many operations that wrote. It is 0 outside tests, and a test sets it with `Engine.HoldCut` (`state/export_test.go`) | The tests in `state/multi_operation_block_test.go` cut a block after several operations and check the log, a replay and the trees | A field of the engine that production code does not set |
| A receipt is read from the trees by entity type and id (`written(ctx, entityType, id)`) | One code path makes a frame, and a receipt needs no knowledge of what the write changed | A receipt states the entity at the block the trees were read at, which may be later than the block of the write |

## The conversion of history

One conversion: storage format 5 from format 4, at `pq.Open`
(`pq/convert_format5.go`). A database below format 4 is refused with a
message that names v0.0.638, and a database of a newer format is refused.

The steps, in order:

1. The conversion refuses a database with a grant or a grant template whose
   rule names a single entity that is not a deployment. The message names up
   to 10 of them. Nothing is written and no copy is made.
2. `VACUUM INTO` writes a copy of the database beside it, as
   `<db>.pre-format-5`.
3. One transaction holds the rest. The indexes of each entity table are
   dropped, the table is renamed to `format4_<name>`, and the schema of
   format 5 creates the entity tables and the log tables.
4. Each old write event that holds a mutation is written as one block by
   `pq.BlockWriter`, the writer the engine uses. The reducer fills the entity
   tables as each block is written.
5. The check runs (see below).
6. The `format4_` tables, `write_events`, `write_event_mutations` and
   `global_seq` are dropped, and the format is set to 5.

On an error the transaction is rolled back and the process stops with
`format 5 conversion: the database is left at format 4, with a copy at
<db>.pre-format-5`, followed by the error. A refusal at step 1 and a failure
of the copy at step 2 stop with `format 5 conversion: the database is left at
format 4`, followed by the error, and name no copy.

| Field | Rule for a historical event |
|---|---|
| `block_seq` | Block n is the n-th old write event that holds a mutation. The numbers start at 1 and have no gap. An old event with no mutation becomes no block, and the count of them is logged |
| `epoch` | 1 |
| The events of a block | The mutations of the old event to one stream, in the order the old event had them, as an event for each run of one author |
| `write_seq` | Counted for each stream from 1 |
| `time` and `author_time` | Both the old `time` |
| `author_kind`, `author`, session | Derived from the actor (see below) |
| `kind` | The old `op`. A create that names a `source_id` is a clone. Any other `op` with a source, and an unknown `op`, stop the conversion |
| `version` | A version the old log states, which it does for a deployment, is kept. Every other core write is counted by the reducer, so the delete of a deployment is its next version. A reported write states 0 |
| `idx` | The position of the mutation in its event |
| `payload` | The bytes as logged, unchanged |
| The seal | Computed by `BlockWriter.Seal` as each block is written |
| The entity tables | Built from the new log by the reducer. Each row holds the `metadata` of its write |

The authors of history (`historyAuthors`):

| Old actor | Mutation | Author |
|---|---|---|
| Above 0 | Any | That user, with no session |
| Below 0 | Any | The user `-actor`, in agent session 0. The old log did not record the session |
| 0 | To the core stream, and a node status | The primary's node. Node 0 until the replay has written the primary's node |
| 0 | An instance status | The node of its instance: from the instance row, else from the logged instance, else the primary's node |
| 0 | A chunk record | The node the record names, else the node of its row, else the primary's node |

The check after the replay:

- The count of mutations written equals the count of the old log.
- Block n is made from the n-th old write event that holds a mutation. Each
  event of the block states the old time as `time` and as `author_time`, and
  an author that the old actor gives.
- Each stream of the block holds the mutations the old event had for it, in
  order, each with the type, id, kind, source and body it had, and with the
  version where the old log stated one.
- `pq.VerifyLog` reads every block against its seal.
- Each rebuilt entity table equals the `format4_` table it replaced on every
  column both hold, apart from the four old write columns. The metadata of a
  row states the block made from the old `seq`, the old `event_time` as the
  time of acceptance, an author that the old actor gives, and the old
  `created_time`.
- Two things the new tables hold and the old did not are left out of the
  comparison: the version that deletes a deployment, and the crash reason of
  a status.

The block numbers differ from the sequences of v0.0.638. Nothing outside the
database holds an old sequence across the upgrade: a node takes a snapshot
when it reconnects, and a browser reopens its stream.

The worker database is converted apart from this, from format 2 to format 3
at its open (`sq/convert_format3.go`). Each cached assignment of
`local_scheduled_instance_cache` is rewritten so its deployment record
carries `WriteMetadata` in place of the former meta
(`DeploymentRecord.AdoptFormerMeta`). The stored projection tree is left as
it is. A worker database below format 2 is refused.

## Checks

- The conversion tests run on the fixture `pq/testdata/format4.sql`: the dump
  of a database written by the code of v0.0.638, with 99 write events,
  sequences 0 to 98, and 104 mutations.
- The conversion ran on a copy of the flippingcopilot primary taken on
  2026-12-02 at v0.0.638: format 4, sequence 8100, 7,753 write events,
  13,087 mutations. It took about 1 second and gave 7,753 blocks numbered 1
  to 7,753, with 3,436 core events and 5,247 reported events. One block
  holds more than one core event. `VerifyLog` passed, a rebuild of the tables
  from the log equalled the tables, and no `format4_` table was left. The
  file grew from 5.9 MB to 8.8 MB, and the copy `.pre-format-5` is 3.9 MB.
- The authors of that history: 629 core events by a user with no session,
  703 by a user in an agent session, 2,104 by a node, and every reported
  event by a node.
- The engine started on the converted copy. The trees and the projection it
  built equal the tables (`Engine.CheckProjection`). `authz.Open`,
  `systemconfig.NewService`, `instances.ScheduleAll` and three runs of
  `instances.SweepDraining` wrote no block, and the 17 instances that are not
  final were unchanged. A second open wrote nothing and made no second copy.
  `secrets.Open` was not run, because the copy has no machine key.
- The worker conversion ran on a copy of the flippingcopilot worker's
  database taken the same day: format 2 with 7 cached assignments, each
  holding the former meta. After the open it is at format 3, each record
  holds `WriteMetadata` with its version, and a second open changed nothing.
- `state/multi_operation_block_test.go` writes blocks of several operations
  through the test seam `Engine.HoldCut`. A walk of 400 operations written
  with a block for each operation (391 blocks) and with blocks of several
  (76 blocks, 53 of them with the events of more than one operation) leaves
  the same events in each stream and the same rows, apart from the block
  number of a write.
- A wipe run of the VM harness passed on 2026-12-02 at the first attempt:
  1,097 flow steps, 29 minutes, and no panic in the primary's journal. The
  primary's database after the run holds 1,259 blocks numbered 1 to 1,259,
  with 456 core events and 990 reported events. 117 blocks hold two core
  events, the operation's and the scheduler's, and 70 blocks write both
  streams. The core events are 228 by a user (218 of them in a user
  session), 224 by a node and 4 by the root key. `VerifyLog` passed and a
  rebuild of the tables from the log equalled the tables.
- No run upgrades a cluster from v0.0.638: the upgrade steps of the VM
  harness upgrade between two builds of one tree. The copies above are the
  check of the conversion.

An allevia database is not opened without the user's word for that occasion.

## What is not done

- A block of several operations in production. The decision is
  `Block.shouldFinalise`.
- Signatures, state roots, the control stream, an elector and a real epoch,
  and a protocol version.
- A public key on the session entities, and the split into a read session
  outside core and a write session in core that was agreed on 2026-12-03.

The data model files stay in `block_log_proposed`. The header of `block.dm`
states what the built log leaves out.
