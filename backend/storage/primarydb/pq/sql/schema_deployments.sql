-- Materialised views of the write log, maintained by the reducer in
-- pq/materialise.go. deployments holds the current row of every live
-- deployment; deployment_versions holds the current version of every live
-- deployment plus every version a retained instance pins, each
-- with the metadata of the write that produced it. A deleted deployment has
-- no current row; its pinned versions stay until the last pin goes, and with
-- them the version that deleted it, which is the last one and has no document.
CREATE TABLE IF NOT EXISTS deployments (
    id           INTEGER PRIMARY KEY CHECK (id BETWEEN 1 AND 16777215),
    space_id     INTEGER NOT NULL,
    name         TEXT    NOT NULL,
    version      INTEGER NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);

CREATE TABLE IF NOT EXISTS deployment_versions (
    deployment_id INTEGER NOT NULL,
    version       INTEGER NOT NULL,
    value         BLOB    NOT NULL,  -- Deployment without version, created_time; empty when deleted
    deleted       INTEGER NOT NULL DEFAULT 0,  -- 1 on the version that deletes the deployment
    metadata      BLOB    NOT NULL,  -- WriteMetadata of the write that made the version
    PRIMARY KEY (deployment_id, version)
);
