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
    enrollment_requested_at INTEGER NOT NULL,  -- epoch ms, 0 outside a request
    last_enrollment_requested_at INTEGER NOT NULL DEFAULT 0,  -- epoch ms, the time of the newest request, kept once it ends
    underlay_address        TEXT    NOT NULL,
    wg_public_key           TEXT    NOT NULL,
    host_addresses          TEXT    NOT NULL,  -- JSON
    host_addresses_unknown  INTEGER NOT NULL,
    metadata                BLOB    NOT NULL  -- WriteMetadata of the last write
);

-- The latest status of each node. updated_at is the time the status was
-- observed, in unix nanos, and orders nothing. Every status the node had is
-- in node_status_history.
CREATE TABLE IF NOT EXISTS node_status (
    node_id            INTEGER PRIMARY KEY,
    updated_at         INTEGER NOT NULL,
    is_connected       INTEGER NOT NULL,
    last_connected_at  INTEGER NOT NULL,  -- epoch ms
    opendeploy_version TEXT    NOT NULL,
    remote_address     TEXT    NOT NULL,
    runtime_versions   TEXT    NOT NULL,
    metadata           BLOB    NOT NULL  -- WriteMetadata of the last write
);

-- Every status a node had, with the columns of node_status. n is the version
-- of the status, which its write states: 1 for the first and the next number
-- for each later one. The last one is the row of node_status.
CREATE TABLE IF NOT EXISTS node_status_history (
    node_id            INTEGER NOT NULL,
    n                  INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    is_connected       INTEGER NOT NULL,
    last_connected_at  INTEGER NOT NULL,
    opendeploy_version TEXT    NOT NULL,
    remote_address     TEXT    NOT NULL,
    runtime_versions   TEXT    NOT NULL,
    metadata           BLOB    NOT NULL,  -- WriteMetadata of the write that made the status
    PRIMARY KEY (node_id, n)
);
