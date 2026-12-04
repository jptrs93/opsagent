-- The complete secondary (worker) schema. A worker's database holds only
-- machine-local runtime state: the durable assignment blobs pushed by the
-- primary, the append-only status history the worker itself writes, sealed
-- copies of the runtime inputs its workloads need for cold start, and small
-- machine-local key/value state. Nothing here is replicated, and none of the
-- primary's control-plane data (users, secrets, plain values, assets, nodes) ever
-- touches this file — a copy of secondary.db carries no cluster credentials
-- or cross-node state.
--
-- scheduled_instance_status holds what the worker reports to the primary: the
-- worker appends rows locally and sends them to the primary, which holds
-- them as the statuses of the instance in primarydb.

-- Small machine-local key/value state, e.g. the worker's cached cluster network
-- parameters (programmed into the network on boot before the primary is
-- reachable). Never replicated.
CREATE TABLE IF NOT EXISTS local_kv (
    key   TEXT PRIMARY KEY,
    value BLOB NOT NULL
);

-- Secondary-local encrypted copies of the runtime inputs (secret and plain value
-- values) referenced by the instances assigned to this node, so a worker can
-- cold-start its workloads while the primary is unreachable. Never replicated;
-- populated only by prepare on the node that needs the value.
--
-- Each row is sealed under this node's own machine KEK, which is independent of
-- the primary's key hierarchy and lives outside the DB — so this file alone
-- decrypts nowhere, including on the primary. There is deliberately no key
-- hierarchy and no recovery slot: the primary is authoritative, so a lost
-- machine key just means refetching.
--
-- Rows never go stale. Secret and plain values are immutable and versioned,
-- so (ref_id, ref_version) always denotes the same value; rotation mints a new
-- value version and reaches this node as a new deployment config version. A row
-- can only become unreferenced, which is what the retention sweep collects.
--
CREATE TABLE IF NOT EXISTS local_runtime_inputs (
    kind        INTEGER NOT NULL,  -- 1=secret, 2=plain value, 3=issued TLS
    ref_id      INTEGER NOT NULL,  -- secret_id / plain_value_id, or deployment id for issued TLS
    ref_version INTEGER NOT NULL,  -- value_version; 0 for issued TLS
    ciphertext  BLOB    NOT NULL,  -- AEAD(value, machine KEK), AAD = kind + ref_id + ref_version
    nonce       BLOB    NOT NULL,
    fetched_at  INTEGER NOT NULL,  -- epoch ms
    PRIMARY KEY (kind, ref_id, ref_version)
);

-- The node's pruned projection tree as last received from the primary: one
-- row for each leaf, and for each branch with no child, under a path of the
-- node's scope. The levels above the scope are one blob in local_kv under
-- projection_tree_spine. Written in the transaction that applies a frame.
-- Nothing reads it yet.
CREATE TABLE IF NOT EXISTS projection_tree (
    path BLOB PRIMARY KEY,     -- each element of the path as 8 bytes, big-endian
    kind INTEGER NOT NULL,     -- 0 = branch with no child, 1 = leaf
    leaf BLOB NOT NULL
) WITHOUT ROWID;

-- Durable copy of each non-final InstanceState blob pushed by the
-- primary. This is the worker's source of truth for what it should be running:
-- each blob is a full assignment with its pinned config version, so workloads
-- cold-start without the primary being reachable.
CREATE TABLE IF NOT EXISTS local_scheduled_instance_cache (
    instance_id INTEGER PRIMARY KEY,
    blob        BLOB NOT NULL
);

-- The statuses of each instance this node runs. A status is a version the
-- node states: 1 for the first status of an instance and the next number for
-- each later one. The row with the greatest version is the current status.
-- The node reports the versions above the one the primary holds, and takes
-- the number after the primary's for its current status when it is behind
-- (app/secondary/cluster_session.go). A row with version 0 is the last
-- status a release before format 4 wrote, which has no number. Rows are
-- never deleted, and this local copy is never replicated.
--
-- Every secondary read here is covered by the primary key.
CREATE TABLE IF NOT EXISTS scheduled_instance_status (
    scheduled_instance_id   INTEGER NOT NULL,
    version                 INTEGER NOT NULL,
    updated_at              INTEGER NOT NULL,  -- the time the node observed the status, unix nanoseconds
    preparer_artifact       TEXT,     -- NULL while no preparer status is recorded
    -- The two preparation stages. There is no stored rollup: it is derived from
    -- this pair on read, so the two cannot disagree with it. Not nullable, since
    -- zero already means UNKNOWN and presence is decided by
    -- preparer_artifact.
    preparer_inputs_status  INTEGER NOT NULL DEFAULT 0,  -- stage 1: assets/secrets/plain values
    preparer_image_status   INTEGER NOT NULL DEFAULT 0,  -- stage 2: build, pull, or download
    runner_pid              INTEGER,  -- NULL while no process is running
    runner_artifact         TEXT,
    runner_status           INTEGER,
    runner_num_restarts     INTEGER,
    runner_last_restart_at  INTEGER,  -- epoch ms
    runner_extra_blob       BLOB    NOT NULL DEFAULT x'',  -- JSON list of network diagnostics, empty when none
    runner_exit_code        INTEGER,
    runner_crash_reason     INTEGER NOT NULL DEFAULT 0,  -- CrashReason, 0 when the status gives none
    PRIMARY KEY (scheduled_instance_id, version)
);
