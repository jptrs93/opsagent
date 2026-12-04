-- State tables, maintained by the reducer in pq/materialise.go. deployments
-- holds the current row of every deployment that is not deleted.
-- deployment_versions holds every version of every deployment: no rule prunes
-- one. A deleted deployment has no current row. Its versions stay, and the
-- last of them is the version that deleted it, which has no document. in_view
-- marks the versions of the view state: the current version of a deployment
-- that is not deleted, each version an instance of the view state pins, and
-- the version that deleted a deployment while another of its versions is in
-- the view state.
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
    in_view       INTEGER NOT NULL DEFAULT 1,  -- 0 once the version left the view state
    metadata      BLOB    NOT NULL,  -- WriteMetadata of the write that made the version
    PRIMARY KEY (deployment_id, version)
);

CREATE INDEX IF NOT EXISTS idx_deployment_versions_deleted
    ON deployment_versions (deployment_id) WHERE deleted = 1;
