-- Materialised views of the write log for the values namespace: one row per
-- live entity in the shape its readers want, rebuilt from the log by
-- RebuildFromLog. Every write goes through the reducer in pq/materialise.go.

-- Next unused id per CoreEntityType, for the tables whose rows are deleted
-- outright and so cannot derive it from MAX(id). Bumped by the reducer on
-- every create or update, read by the writers.
CREATE TABLE IF NOT EXISTS entity_ids (
    entity_type INTEGER PRIMARY KEY,
    next        INTEGER NOT NULL
);

-- What the prune rules removed, per CoreEntityType: the entities, and the
-- versions of them. A status is counted as a version. The tables no longer
-- hold what a rule removed, so the count is state: the reducer adds to it in
-- the transaction that removes the rows, and RebuildFromLog builds it again.
CREATE TABLE IF NOT EXISTS pruned_counts (
    entity_type INTEGER PRIMARY KEY,
    entities    INTEGER NOT NULL DEFAULT 0,
    versions    INTEGER NOT NULL DEFAULT 0
);

-- The size of the write log: the bytes of every block, each as a record of a
-- file of blocks (pq/blockfile.go). The write of a block adds the size of the
-- block in its transaction. A database with no row is measured at Open.
CREATE TABLE IF NOT EXISTS log_size (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    bytes INTEGER NOT NULL
);

-- Plain values and secrets share one file system per space with these folders.
--
-- No table of this namespace states that a key is unique among its siblings.
-- The law holds at the end of a write event and not between its mutations
-- (two entities of one event may exchange keys), and SQLite checks a unique
-- constraint at each statement. The write checks the law before it applies.
CREATE TABLE IF NOT EXISTS value_directories (
    id           INTEGER PRIMARY KEY,
    space_id     INTEGER NOT NULL,
    parent_id    INTEGER NOT NULL,  -- 0 = the implicit root
    key          TEXT    NOT NULL,
    metadata     BLOB    NOT NULL   -- WriteMetadata of the last write
);

-- The identity: placement, key, and the newest value version. metadata is
-- the entity's last write of any kind.
CREATE TABLE IF NOT EXISTS secrets (
    id            INTEGER PRIMARY KEY,
    space_id      INTEGER NOT NULL,
    directory_id  INTEGER NOT NULL,  -- 0 = the implicit root
    key           TEXT    NOT NULL,
    value_version INTEGER NOT NULL,
    metadata      BLOB    NOT NULL   -- WriteMetadata of the last write
);

-- One row per value write, every version of a live secret. metadata is the
-- write that produced the version; renames and moves never touch it.
CREATE TABLE IF NOT EXISTS secret_versions (
    secret_id     INTEGER NOT NULL,
    value_version INTEGER NOT NULL,
    smk_version   INTEGER NOT NULL,  -- SMK generation the value is sealed under
    ciphertext    BLOB    NOT NULL,
    nonce         BLOB    NOT NULL,
    metadata      BLOB    NOT NULL,  -- WriteMetadata of the write that made the version
    PRIMARY KEY (secret_id, value_version)
);

CREATE TABLE IF NOT EXISTS configs (
    id            INTEGER PRIMARY KEY,
    space_id      INTEGER NOT NULL,
    directory_id  INTEGER NOT NULL,  -- 0 = the implicit root
    key           TEXT    NOT NULL,
    value_version INTEGER NOT NULL,
    metadata      BLOB    NOT NULL   -- WriteMetadata of the last write
);

CREATE TABLE IF NOT EXISTS config_versions (
    config_id     INTEGER NOT NULL,
    value_version INTEGER NOT NULL,
    value         TEXT    NOT NULL,
    metadata      BLOB    NOT NULL,  -- WriteMetadata of the write that made the version
    PRIMARY KEY (config_id, value_version)
);

-- The sibling namespace: one row per directory, secret, and plain value under its
-- path component, which resolves a path in one lookup across the three
-- tables. kind is the CoreEntityType value.
CREATE TABLE IF NOT EXISTS value_keys (
    space_id  INTEGER NOT NULL,
    parent_id INTEGER NOT NULL,  -- 0 = the implicit root
    key       TEXT    NOT NULL,
    kind      INTEGER NOT NULL,
    id        INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_value_keys_key ON value_keys (space_id, parent_id, key);

CREATE UNIQUE INDEX IF NOT EXISTS idx_value_keys_entity ON value_keys (kind, id);
