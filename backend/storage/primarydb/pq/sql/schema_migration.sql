-- What the cluster prepared for the migration to the next storage format.
-- Not materialisations of the log: a database rebuilt from its blocks holds
-- neither, and the preparation is made again.

CREATE TABLE IF NOT EXISTS migration_founding (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    root_key_id INTEGER NOT NULL,
    data_blob   BLOB    NOT NULL
);

CREATE TABLE IF NOT EXISTS migration_node_keys (
    node_id            INTEGER PRIMARY KEY,
    signing_public_key BLOB    NOT NULL
);
