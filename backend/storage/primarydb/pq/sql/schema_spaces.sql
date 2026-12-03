-- Materialised view of the write log: one row per live space, maintained by
-- the reducer in pq/materialise.go. Spaces 0 (_system) and 1 (global) are
-- written in block 1 of a fresh database by pq.Open. metadata is the write
-- metadata of the last write.
CREATE TABLE IF NOT EXISTS spaces (
    id         INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 65535),
    name       TEXT    NOT NULL DEFAULT '',
    metadata   BLOB    NOT NULL  -- WriteMetadata of the last write
);
