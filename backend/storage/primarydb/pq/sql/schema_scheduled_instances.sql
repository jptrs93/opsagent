-- State tables, maintained by the reducer in pq/materialise.go.
-- scheduled_instances holds every instance: no rule prunes one. in_view marks
-- the instances of the view state, which are every non-final instance plus,
-- per ordinal of a deployment that is not deleted and has no non-final
-- instance, its newest final one. An instance that left the view state does
-- not return to it. The row is rewritten on each state change and carries the
-- metadata of the last write.
CREATE TABLE IF NOT EXISTS scheduled_instances (
    id                      INTEGER PRIMARY KEY,
    deployment_id           INTEGER NOT NULL,
    deployment_version      INTEGER NOT NULL,  -- pinned deployment_versions row
    node_id                 INTEGER NOT NULL,
    instance_ordinal        INTEGER NOT NULL,
    state                   INTEGER NOT NULL,  -- InstanceTarget
    pending_resource        INTEGER NOT NULL DEFAULT 0,  -- PendingResource, stated while the state is PENDING
    in_view                 INTEGER NOT NULL DEFAULT 1,  -- 0 once the instance left the view state
    metadata                BLOB    NOT NULL  -- WriteMetadata of the last write
);

CREATE INDEX IF NOT EXISTS idx_scheduled_instances_deployment_ordinal
    ON scheduled_instances (deployment_id, instance_ordinal, id);

CREATE INDEX IF NOT EXISTS idx_scheduled_instances_node
    ON scheduled_instances (node_id);

-- The instances a node holds or that wait for it: every state but FINALIZED (2).
CREATE INDEX IF NOT EXISTS idx_scheduled_instances_node_live
    ON scheduled_instances (node_id) WHERE state != 2;

CREATE INDEX IF NOT EXISTS idx_scheduled_instances_view
    ON scheduled_instances (id) WHERE in_view = 1;

-- The latest status of each instance. updated_at is the time the node
-- observed the status, in unix nanos, and orders nothing. Every status the
-- instance had is in scheduled_instance_status_history.
CREATE TABLE IF NOT EXISTS scheduled_instance_status (
    scheduled_instance_id   INTEGER PRIMARY KEY,
    updated_at              INTEGER NOT NULL,
    preparer_artifact       TEXT,     -- NULL while no preparer status is recorded
    preparer_inputs_status  INTEGER NOT NULL DEFAULT 0,  -- stage 1: assets/secrets/plain values
    preparer_image_status   INTEGER NOT NULL DEFAULT 0,  -- stage 2: build, pull, or download
    runner_pid              INTEGER,
    runner_artifact         TEXT,
    runner_status           INTEGER,
    runner_num_restarts     INTEGER,
    runner_last_restart_at  INTEGER,  -- epoch ms
    runner_extra_blob       BLOB    NOT NULL DEFAULT x'',  -- JSON list of network diagnostics
    runner_exit_code        INTEGER,
    runner_crash_reason     INTEGER NOT NULL DEFAULT 0,  -- CrashReason value
    runner_devices          TEXT    NOT NULL DEFAULT '',  -- JSON list of the device ids the run holds, empty for none
    metadata                BLOB    NOT NULL  -- WriteMetadata of the last write
);

-- Every status an instance had, with the columns of
-- scheduled_instance_status. n is the version of the status, which its write
-- states: 1 for the first and the next number for each later one. The last
-- one is the row of scheduled_instance_status.
CREATE TABLE IF NOT EXISTS scheduled_instance_status_history (
    scheduled_instance_id   INTEGER NOT NULL,
    n                       INTEGER NOT NULL,
    updated_at              INTEGER NOT NULL,
    preparer_artifact       TEXT,
    preparer_inputs_status  INTEGER NOT NULL DEFAULT 0,
    preparer_image_status   INTEGER NOT NULL DEFAULT 0,
    runner_pid              INTEGER,
    runner_artifact         TEXT,
    runner_status           INTEGER,
    runner_num_restarts     INTEGER,
    runner_last_restart_at  INTEGER,
    runner_extra_blob       BLOB    NOT NULL DEFAULT x'',
    runner_exit_code        INTEGER,
    runner_crash_reason     INTEGER NOT NULL DEFAULT 0,
    runner_devices          TEXT    NOT NULL DEFAULT '',
    metadata                BLOB    NOT NULL,  -- WriteMetadata of the write that made the status
    PRIMARY KEY (scheduled_instance_id, n)
);
