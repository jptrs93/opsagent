CREATE TABLE IF NOT EXISTS service_accounts (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);

CREATE TABLE IF NOT EXISTS instance_sessions (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the create
);
