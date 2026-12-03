CREATE TABLE IF NOT EXISTS node_access_policies (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
