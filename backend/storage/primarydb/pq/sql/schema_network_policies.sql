-- Materialised view of the write log: one row per live network policy,
-- maintained by the reducer in pq/materialise.go. data_blob is the
-- NetworkPolicy without its created_time, which is in the metadata.
CREATE TABLE IF NOT EXISTS network_policies (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
