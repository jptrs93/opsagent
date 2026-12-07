-- Materialised views of the write log, maintained by the reducer in
-- pq/materialise.go. metadata is the write metadata of the last write. A node
-- is never deleted: eviction is a status.
CREATE TABLE IF NOT EXISTS nodes (
    id                      INTEGER PRIMARY KEY,
    name                    TEXT    NOT NULL,
    identifier              TEXT    NOT NULL UNIQUE,
    status                  INTEGER NOT NULL,
    roles                   TEXT    NOT NULL,  -- JSON
    enrolled_time           INTEGER NOT NULL,  -- epoch ms, 0 until accept
    invite                  INTEGER NOT NULL DEFAULT 0,  -- the node invite the request of the node followed, 0 when none
    underlay_address        TEXT    NOT NULL,
    wg_public_key           TEXT    NOT NULL,
    host_addresses          TEXT    NOT NULL,  -- JSON
    architecture            INTEGER NOT NULL DEFAULT 0,  -- CpuArchitecture, 0 when the node has not stated it
    capacity                BLOB,              -- NodeCapacity, NULL when the node has not stated it
    reported_agent          BLOB,              -- RunningRelease, NULL when the node has not stated it
    software                BLOB,              -- NodeSoftware, NULL when none is wanted
    profile                 INTEGER NOT NULL DEFAULT 0,  -- the node profile, 0 when none
    metadata                BLOB    NOT NULL  -- WriteMetadata of the last write
);

-- A node invite is a materialised view of the write log, one row for each,
-- with the entity as data_blob.
CREATE TABLE IF NOT EXISTS node_invites (
    id        INTEGER PRIMARY KEY,
    data_blob BLOB    NOT NULL,   -- NodeInvite
    metadata  BLOB    NOT NULL  -- WriteMetadata of the last write
);

-- The latest status the primary observed of each node. updated_at is the
-- time the status was observed, in unix nanos, and orders nothing. Every
-- status the node had is in node_observed_status_history.
CREATE TABLE IF NOT EXISTS node_observed_status (
    node_id            INTEGER PRIMARY KEY,
    updated_at         INTEGER NOT NULL,
    is_connected       INTEGER NOT NULL,
    last_connected_at  INTEGER NOT NULL,  -- epoch ms
    remote_address     TEXT    NOT NULL,
    metadata           BLOB    NOT NULL  -- WriteMetadata of the last write
);

-- Every status the primary observed of a node, with the columns of
-- node_observed_status. n is the version of the status, which its write
-- states: 1 for the first and the next number for each later one. The last
-- one is the row of node_observed_status.
CREATE TABLE IF NOT EXISTS node_observed_status_history (
    node_id            INTEGER NOT NULL,
    n                  INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    is_connected       INTEGER NOT NULL,
    last_connected_at  INTEGER NOT NULL,
    remote_address     TEXT    NOT NULL,
    metadata           BLOB    NOT NULL,  -- WriteMetadata of the write that made the status
    PRIMARY KEY (node_id, n)
);

-- The latest status each node stated of its reconciliation, and every status
-- it stated, numbered as the statuses the primary observed are.
CREATE TABLE IF NOT EXISTS node_reported_status (
    node_id   INTEGER PRIMARY KEY,
    status    BLOB    NOT NULL,  -- NodeReportedStatus
    metadata  BLOB    NOT NULL  -- WriteMetadata of the last write
);

CREATE TABLE IF NOT EXISTS node_reported_status_history (
    node_id   INTEGER NOT NULL,
    n         INTEGER NOT NULL,
    status    BLOB    NOT NULL,
    metadata  BLOB    NOT NULL,  -- WriteMetadata of the write that made the status
    PRIMARY KEY (node_id, n)
);
