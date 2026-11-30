-- The write log: one envelope per committed global_seq and its mutations in
-- publication order, the same bytes the event stream carries. The entity
-- tables are materialised views of this log; asset_store (node-local
-- placement, reconciled from disk and S3) and global_seq are not. Rows are
-- never updated or deleted and there is no compaction.
CREATE TABLE IF NOT EXISTS write_events (
    seq   INTEGER PRIMARY KEY,
    time  INTEGER NOT NULL,  -- epoch ms
    actor INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS write_event_mutations (
    seq         INTEGER NOT NULL REFERENCES write_events (seq),
    idx         INTEGER NOT NULL,
    entity_type INTEGER NOT NULL,  -- CoreEntityType value
    entity_id   INTEGER NOT NULL,
    op          INTEGER NOT NULL,  -- AuthzVerb value: 1 create / 2 update / 3 delete
    payload     BLOB,              -- encoded CoreEntity, NULL for a delete
    version      INTEGER,          -- deployment counters carried over from before the reducer derived them
    spec_version INTEGER,          -- NULL on every row written since
    source_id    INTEGER,          -- on a create row: the entity a clone is made from. NULL on every other row
    PRIMARY KEY (seq, idx)
);

CREATE INDEX IF NOT EXISTS idx_write_event_mutations_entity ON write_event_mutations (entity_type, entity_id, seq);

-- The payload format of the log. 3 is the contract in which a grant selects
-- its users and a global rule is a grant. 4 is the contract in which a
-- deployment, a secret, a plain value and an asset keep one space in every
-- logged payload and an instance carries no space. pq.Open converts a format
-- 2 or 3 log once and refuses anything older: 1 was the v0.0.615 log,
-- converted by the v0.0.616 open, and that code is gone.
CREATE TABLE IF NOT EXISTS format_version (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL
);
