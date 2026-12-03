-- Materialised view of the write log: the one live settings document,
-- maintained by the reducer in pq/materialise.go. Earlier revisions live in
-- the log. metadata is the write metadata of the last write.
CREATE TABLE IF NOT EXISTS system_config (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    config_blob BLOB    NOT NULL,
    metadata    BLOB    NOT NULL  -- WriteMetadata of the last write
);
