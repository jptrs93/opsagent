CREATE TABLE IF NOT EXISTS node_profiles (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
