-- The write log, as blocks. A block is what one cut wrote: the events of each
-- stream it writes, the time of those writes, and the head of every stream
-- after it. The first block
-- is 1 and the numbers have no gap. The entity tables are materialised views
-- of this log; asset_store (node-local placement, reconciled from disk and
-- S3) is not. Rows are never updated or deleted and there is no compaction.
--
-- The stream of blocks is blocks in order of block_seq, with the events of
-- each stream joined on block_seq. One stream alone is its events table in
-- order of write_seq. An event is the mutations one author wrote to one
-- stream in one operation; idx is the position of a mutation in its event.
CREATE TABLE IF NOT EXISTS blocks (
    block_seq          INTEGER PRIMARY KEY,
    epoch              INTEGER NOT NULL,
    time               INTEGER NOT NULL,  -- the leader's clock at the block, epoch ms: the time of every write of it
    core_write_seq     INTEGER NOT NULL,  -- the seal: the head of each stream after the block
    core_hash          BLOB    NOT NULL,
    reported_write_seq INTEGER NOT NULL,
    reported_hash      BLOB    NOT NULL
);

CREATE TABLE IF NOT EXISTS core_write_events (
    write_seq    INTEGER PRIMARY KEY,  -- the number of the event in its stream
    block_seq    INTEGER NOT NULL,
    author_kind  INTEGER NOT NULL,     -- AuthorKind value
    author       INTEGER NOT NULL,     -- the id of the user or the node. 0 for the root key
    session_kind INTEGER NOT NULL,     -- 0 for a write made in no session / 1 user session / 2 agent session
    session_id   INTEGER NOT NULL,     -- 0 where the session is not recorded
    author_time  INTEGER NOT NULL,     -- the author's clock, epoch ms
    operation_group INTEGER NOT NULL DEFAULT 0  -- OperationGroup value. 0 where no group is stated
);

CREATE INDEX IF NOT EXISTS idx_core_write_events_block ON core_write_events (block_seq);

CREATE TABLE IF NOT EXISTS core_write_event_mutations (
    write_seq   INTEGER NOT NULL,
    idx         INTEGER NOT NULL,
    entity_type INTEGER NOT NULL,  -- CoreEntityType value
    entity_id   INTEGER NOT NULL,
    kind        INTEGER NOT NULL,  -- MutationKind value: 1 create / 2 update / 3 delete / 5 clone
    version     INTEGER NOT NULL,  -- the version the write makes
    source_id   INTEGER NOT NULL,  -- a clone alone: the entity it is made from
    payload     BLOB,              -- encoded CoreEntity, NULL for a delete
    PRIMARY KEY (write_seq, idx)
);

CREATE INDEX IF NOT EXISTS idx_core_write_event_mutations_entity ON core_write_event_mutations (entity_type, entity_id, write_seq);

CREATE TABLE IF NOT EXISTS reported_write_events (
    write_seq    INTEGER PRIMARY KEY,
    block_seq    INTEGER NOT NULL,
    author_kind  INTEGER NOT NULL,
    author       INTEGER NOT NULL,
    session_kind INTEGER NOT NULL,
    session_id   INTEGER NOT NULL,
    author_time  INTEGER NOT NULL,
    operation_group INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_reported_write_events_block ON reported_write_events (block_seq);

CREATE TABLE IF NOT EXISTS reported_write_event_mutations (
    write_seq   INTEGER NOT NULL,
    idx         INTEGER NOT NULL,
    entity_type INTEGER NOT NULL,
    entity_id   INTEGER NOT NULL,
    kind        INTEGER NOT NULL,
    version     INTEGER NOT NULL,  -- 0: a write to this stream states none
    source_id   INTEGER NOT NULL,
    payload     BLOB,
    PRIMARY KEY (write_seq, idx)
);

CREATE INDEX IF NOT EXISTS idx_reported_write_event_mutations_entity ON reported_write_event_mutations (entity_type, entity_id, write_seq);

-- The storage format. 4 is the format of v0.0.638, which pq.Open converts
-- once and refuses anything older. 5 is the log as blocks, with a table of
-- events for each stream, and the write metadata of every entity as one
-- column.
CREATE TABLE IF NOT EXISTS format_version (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL
);
