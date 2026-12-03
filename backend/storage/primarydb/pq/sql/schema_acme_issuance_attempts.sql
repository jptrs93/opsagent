-- Materialised view of the write log: one row per ACME issuance attempt,
-- maintained by the reducer in pq/materialise.go. data_blob is the
-- AcmeIssuanceAttempt without its id, which is the key. hostname and open
-- repeat fields of the blob for the index: at most one open attempt for a
-- hostname.
CREATE TABLE IF NOT EXISTS acme_issuance_attempts (
    id           INTEGER PRIMARY KEY,
    hostname     TEXT    NOT NULL,
    open         INTEGER NOT NULL,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);

CREATE UNIQUE INDEX IF NOT EXISTS acme_issuance_attempts_one_open ON acme_issuance_attempts (hostname) WHERE open = 1;
CREATE INDEX IF NOT EXISTS acme_issuance_attempts_hostname ON acme_issuance_attempts (hostname, id);
