-- Materialised view of the write log: one row per live keyslot, keyed by its
-- entity id, maintained by the reducer in pq/materialise.go. kind and node_id
-- are the wrapping: 1 = machine key of node_id, 2 = the root key of a cluster
-- from before the root_keys table, with kdf_salt, which an open moves into a
-- root key. The reducer copies the wrapped bytes as logged and never opens
-- them.
CREATE TABLE IF NOT EXISTS secret_keyslots (
    id          INTEGER PRIMARY KEY,
    kind        INTEGER NOT NULL,
    node_id     INTEGER NOT NULL,   -- the node whose machine key wraps the SMK; 0 for kind 2
    smk_version INTEGER NOT NULL,   -- which SMK generation this wraps
    wrapped_smk BLOB    NOT NULL,   -- SMK sealed under this slot's KEK
    nonce       BLOB    NOT NULL,   -- AEAD nonce for wrapped_smk
    kdf_salt    BLOB,               -- Argon2id salt (kind 2 only)
    metadata    BLOB    NOT NULL,  -- WriteMetadata of the last write
    UNIQUE (kind, node_id)
);

CREATE TABLE IF NOT EXISTS root_keys (
    id        INTEGER PRIMARY KEY,
    data_blob BLOB    NOT NULL,
    metadata  BLOB    NOT NULL
);
