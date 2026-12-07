PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE system_config (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    config_blob BLOB    NOT NULL,
    metadata    BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE acme_issuance_attempts (
    id           INTEGER PRIMARY KEY,
    hostname     TEXT    NOT NULL,
    open         INTEGER NOT NULL,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE asset_directories (
    id           INTEGER PRIMARY KEY,
    space_id     INTEGER NOT NULL,
    parent_id    INTEGER NOT NULL,  -- 0 = the implicit root
    key          TEXT    NOT NULL,
    metadata     BLOB    NOT NULL   -- WriteMetadata of the last write
);
CREATE TABLE assets (
    id            INTEGER PRIMARY KEY,
    space_id      INTEGER NOT NULL,
    directory_id  INTEGER NOT NULL,  -- 0 = the implicit root
    key           TEXT    NOT NULL,
    value_version INTEGER NOT NULL,
    metadata      BLOB    NOT NULL   -- WriteMetadata of the last write
);
CREATE TABLE asset_versions (
    asset_id      INTEGER NOT NULL,
    value_version INTEGER NOT NULL,
    sha256        TEXT    NOT NULL,
    size_bytes    INTEGER NOT NULL,
    storage_key   TEXT    NOT NULL,  -- physical name of the content (asset_store.id)
    metadata      BLOB    NOT NULL,  -- WriteMetadata of the write that made the version
    PRIMARY KEY (asset_id, value_version)
);
CREATE TABLE asset_keys (
    space_id  INTEGER NOT NULL,
    parent_id INTEGER NOT NULL,  -- 0 = the implicit root
    key       TEXT    NOT NULL,
    kind      INTEGER NOT NULL,  -- CoreEntityType value
    id        INTEGER NOT NULL
);
CREATE TABLE asset_store (
    id            TEXT    PRIMARY KEY,         -- storage key: LargeAssetsDir/<id> locally, <s3-path>/<id> in S3
    sha256        TEXT    NOT NULL DEFAULT '', -- '' while an upload is staging
    size_bytes    INTEGER NOT NULL DEFAULT 0,
    local_status  INTEGER NOT NULL DEFAULT 0,
    remote_status INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL             -- epoch ms
);
CREATE TABLE authz_grant_templates (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL,
    builtin      INTEGER NOT NULL,
    data_blob    BLOB    NOT NULL,  -- AuthzGrantTemplateSpec
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE authz_grants (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL,
    disabled     INTEGER NOT NULL,
    builtin      INTEGER NOT NULL,  -- AuthzGrantBuiltin value
    template_id  INTEGER NOT NULL,
    data_blob    BLOB    NOT NULL,  -- AuthzGrant
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO authz_grants VALUES(1,'logs of a node',0,0,0,X'0801120e6c6f6773206f662061206e6f64652a050a030a0101322a0a280a020a0012220a050a030a0105120212001a050a030a0102220e0a0c0a040a0210040a040a021007',X'0a0b08151020188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
CREATE TABLE log_chunks (
    id            INTEGER PRIMARY KEY,
    node_id       INTEGER NOT NULL,
    deployment_id INTEGER NOT NULL,
    day           INTEGER NOT NULL,  -- UTC days since the epoch
    level         INTEGER NOT NULL,
    file_seq      INTEGER NOT NULL,  -- the file's own number on the node
    min_time      INTEGER NOT NULL,  -- epoch ns
    max_time      INTEGER NOT NULL,  -- epoch ns
    row_count     INTEGER NOT NULL,
    size_bytes    INTEGER NOT NULL,
    sha256        BLOB    NOT NULL,
    is_local      INTEGER NOT NULL,
    archive       INTEGER NOT NULL,  -- 0 = none, 1 = s3
    archived_time INTEGER NOT NULL,  -- epoch ms of the write that first set archive; 0 = never
    metadata      BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO log_chunks VALUES(1,2,0,20000,1,1,1,2,3,4,X'0000000000000000000000000000000000000000000000000000000000000000',1,0,0,X'0a0b08151005188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
INSERT INTO log_chunks VALUES(2,2,4,20000,1,2,1,2,3,4,X'0000000000000000000000000000000000000000000000000000000000000000',1,0,0,X'0a0b08151005188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
INSERT INTO log_chunks VALUES(3,2,7,20000,1,3,1,2,3,4,X'0000000000000000000000000000000000000000000000000000000000000000',1,0,0,X'0a0b08151005188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
CREATE TABLE deployment_metrics_chunks (
    id            INTEGER PRIMARY KEY,
    node_id       INTEGER NOT NULL,
    deployment_id INTEGER NOT NULL,
    day           INTEGER NOT NULL,  -- UTC days since the epoch
    file_seq      INTEGER NOT NULL,  -- the file's own number on the node
    min_time      INTEGER NOT NULL,  -- epoch ms
    max_time      INTEGER NOT NULL,  -- epoch ms
    row_count     INTEGER NOT NULL,
    size_bytes    INTEGER NOT NULL,
    sha256        BLOB    NOT NULL,
    is_local      INTEGER NOT NULL,
    archive       INTEGER NOT NULL,  -- 0 = none, 1 = s3
    archived_time INTEGER NOT NULL,  -- epoch ms of the write that first set archive; 0 = never
    metadata      BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE node_metrics_chunks (
    id            INTEGER PRIMARY KEY,
    node_id       INTEGER NOT NULL,
    day           INTEGER NOT NULL,  -- UTC days since the epoch
    file_seq      INTEGER NOT NULL,  -- the file's own number on the node
    min_time      INTEGER NOT NULL,  -- epoch ms
    max_time      INTEGER NOT NULL,  -- epoch ms
    row_count     INTEGER NOT NULL,
    size_bytes    INTEGER NOT NULL,
    sha256        BLOB    NOT NULL,
    is_local      INTEGER NOT NULL,
    archive       INTEGER NOT NULL,  -- 0 = none, 1 = s3
    archived_time INTEGER NOT NULL,  -- epoch ms of the write that first set archive; 0 = never
    metadata      BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE deployments (
    id           INTEGER PRIMARY KEY CHECK (id BETWEEN 1 AND 16777215),
    space_id     INTEGER NOT NULL,
    name         TEXT    NOT NULL,
    version      INTEGER NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO deployments VALUES(1,0,'opendeploy',2,X'0a0b080f1015188adfd1eba434120d08011002188adfd1eba43428011883dfd1eba434');
INSERT INTO deployments VALUES(2,0,'opendeploy-net',2,X'0a0b08101017188bdfd1eba434120d08011002188bdfd1eba43428011884dfd1eba434');
INSERT INTO deployments VALUES(3,0,'opendeploy',2,X'0a0b08111019188cdfd1eba434120d08011002188cdfd1eba43428011886dfd1eba434');
INSERT INTO deployments VALUES(4,0,'opendeploy-net',2,X'0a0b0812101b188cdfd1eba434120d08011002188cdfd1eba43428011887dfd1eba434');
INSERT INTO deployments VALUES(7,1,'web',1,X'0a0b0814101e188edfd1eba434120d08011001188edfd1eba4342801188edfd1eba434');
CREATE TABLE deployment_versions (
    deployment_id INTEGER NOT NULL,
    version       INTEGER NOT NULL,
    value         BLOB    NOT NULL,  -- Deployment without version, created_time; empty when deleted
    deleted       INTEGER NOT NULL DEFAULT 0,  -- 1 on the version that deletes the deployment
    in_view       INTEGER NOT NULL DEFAULT 1,  -- 0 once the version left the view state
    metadata      BLOB    NOT NULL,  -- WriteMetadata of the write that made the version
    PRIMARY KEY (deployment_id, version)
);
INSERT INTO deployment_versions VALUES(1,1,X'120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634312001120208022a09080112050a030a0101',0,1,X'0a0b080310031883dfd1eba434120d080110011883dfd1eba43428021883dfd1eba434');
INSERT INTO deployment_versions VALUES(2,1,X'120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634312001120208012a09080112050a030a0101',0,1,X'0a0b080410051884dfd1eba434120d080110011884dfd1eba43428021884dfd1eba434');
INSERT INTO deployment_versions VALUES(3,1,X'120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634322001120208022a09080112050a030a0102',0,1,X'0a0b080710091886dfd1eba434120d080110011886dfd1eba43428021886dfd1eba434');
INSERT INTO deployment_versions VALUES(4,1,X'120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634322001120208012a09080112050a030a0102',0,1,X'0a0b0808100b1887dfd1eba434120d080110011887dfd1eba43428021887dfd1eba434');
INSERT INTO deployment_versions VALUES(5,1,X'120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634322001120208022a09080112050a030a0104',0,0,X'0a0b080d10111889dfd1eba434120d080110011889dfd1eba43428021889dfd1eba434');
INSERT INTO deployment_versions VALUES(6,1,X'120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634322001120208012a09080112050a030a0104',0,0,X'0a0b080e1013188adfd1eba434120d08011001188adfd1eba4342802188adfd1eba434');
INSERT INTO deployment_versions VALUES(1,2,X'120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634332001120208022a09080112050a030a0101',0,1,X'0a0b080f1015188adfd1eba434120d08011002188adfd1eba43428011883dfd1eba434');
INSERT INTO deployment_versions VALUES(2,2,X'120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634332001120208012a09080112050a030a0101',0,1,X'0a0b08101017188bdfd1eba434120d08011002188bdfd1eba43428011884dfd1eba434');
INSERT INTO deployment_versions VALUES(3,2,X'120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634332001120208022a09080112050a030a0102',0,1,X'0a0b08111019188cdfd1eba434120d08011002188cdfd1eba43428011886dfd1eba434');
INSERT INTO deployment_versions VALUES(4,2,X'120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634332001120208012a09080112050a030a0102',0,1,X'0a0b0812101b188cdfd1eba434120d08011002188cdfd1eba43428011887dfd1eba434');
INSERT INTO deployment_versions VALUES(5,2,X'',1,0,X'0a0b0813101d188ddfd1eba434120d08011002188ddfd1eba43428011889dfd1eba434');
INSERT INTO deployment_versions VALUES(6,2,X'',1,0,X'0a0b0813101d188ddfd1eba434120d08011002188ddfd1eba4342801188adfd1eba434');
INSERT INTO deployment_versions VALUES(7,1,X'1203776562180122250a1f0a1d0a0f120d0a0b6578616d706c652f61707012080a04313030302a002001120208022a09080112050a030a0102',0,1,X'0a0b0814101e188edfd1eba434120d08011001188edfd1eba4342801188edfd1eba434');
CREATE TABLE network_policies (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO network_policies VALUES(1,X'10011a060a040a02080122060a0412020804',X'0a0b08151020188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
INSERT INTO network_policies VALUES(2,X'10011a060a040a02080122060a040a020802',X'0a0b08151020188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
CREATE TABLE nix_store_resets (
    id           INTEGER PRIMARY KEY,
    repo         TEXT    NOT NULL UNIQUE,
    requested_at INTEGER NOT NULL,  -- epoch ms
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE node_access_policies (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO node_access_policies VALUES(1,X'121173797374656d5f6576657279776865726520012a02120032140a020a00120e0a050a030a010112050a030a0100',X'0a0b0801100118ffded1eba434120b100118ffded1eba434280318ffded1eba434');
INSERT INTO node_access_policies VALUES(2,X'1215616c6c5f7370616365735f6576657279776865726520022a02120032110a020a00120b0a050a030a010112021200',X'0a0b0801100118ffded1eba434120b100118ffded1eba434280318ffded1eba434');
CREATE TABLE nodes (
    id                      INTEGER PRIMARY KEY,
    name                    TEXT    NOT NULL,
    identifier              TEXT    NOT NULL UNIQUE,
    status                  INTEGER NOT NULL,
    roles                   TEXT    NOT NULL,  -- JSON
    enrolled_time           INTEGER NOT NULL,  -- epoch ms, 0 until accept
    enrollment_requested_at INTEGER NOT NULL,  -- epoch ms, 0 outside a request
    last_enrollment_requested_at INTEGER NOT NULL DEFAULT 0,  -- epoch ms, the time of the newest request, kept once it ends
    underlay_address        TEXT    NOT NULL,
    wg_public_key           TEXT    NOT NULL,
    host_addresses          TEXT    NOT NULL,  -- JSON
    host_addresses_unknown  INTEGER NOT NULL,
    metadata                BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO nodes VALUES(1,'primary','primary',4,'[0]',1796595806079,0,0,'192.0.2.1','','[]',0,X'0a0b0801100118ffded1eba434120b100118ffded1eba434280318ffded1eba434');
INSERT INTO nodes VALUES(2,'worker-a','worker-a',4,'[1]',1796595806086,0,1796595806085,'192.0.2.10','key-worker-a','["192.0.2.10"]',0,X'0a0b080610081886dfd1eba434120d080110021886dfd1eba43428011885dfd1eba434');
INSERT INTO nodes VALUES(3,'worker-b','worker-b',3,'[1]',0,0,1796595806088,'192.0.2.11','key-worker-b','["192.0.2.11"]',0,X'0a0b080a100e1888dfd1eba434120d080110021888dfd1eba43428021888dfd1eba434');
INSERT INTO nodes VALUES(4,'worker-c','worker-c',8,'[1]',1796595806089,0,1796595806088,'192.0.2.12','key-worker-c','["192.0.2.12"]',0,X'0a0b0813101d188ddfd1eba434120d08011003188ddfd1eba43428011888dfd1eba434');
CREATE TABLE node_status (
    node_id            INTEGER PRIMARY KEY,
    updated_at         INTEGER NOT NULL,
    is_connected       INTEGER NOT NULL,
    last_connected_at  INTEGER NOT NULL,  -- epoch ms
    opendeploy_version TEXT    NOT NULL,
    remote_address     TEXT    NOT NULL,
    runtime_versions   TEXT    NOT NULL,
    metadata           BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO node_status VALUES(2,1796595806097521000,1,1796595806085,'v0.0.643','192.0.2.10','containerd 1.7',X'0a0b081710071891dfd1eba434120d080110021891dfd1eba43428021885dfd1eba434');
INSERT INTO node_status VALUES(3,1796595806088145000,1,1796595806088,'v0.0.642','192.0.2.11','',X'0a0b080910021888dfd1eba434120d080110011888dfd1eba43428021888dfd1eba434');
INSERT INTO node_status VALUES(4,1796595806093640000,0,0,'','','',X'0a0b08131004188ddfd1eba434120d08011002188ddfd1eba43428011888dfd1eba434');
CREATE TABLE node_status_history (
    node_id            INTEGER NOT NULL,
    n                  INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    is_connected       INTEGER NOT NULL,
    last_connected_at  INTEGER NOT NULL,
    opendeploy_version TEXT    NOT NULL,
    remote_address     TEXT    NOT NULL,
    runtime_versions   TEXT    NOT NULL,
    metadata           BLOB    NOT NULL,  -- WriteMetadata of the write that made the status
    PRIMARY KEY (node_id, n)
);
INSERT INTO node_status_history VALUES(2,1,1796595806086083000,1,1796595806085,'v0.0.642','192.0.2.10','',X'0a0b080510011885dfd1eba434120d080110011885dfd1eba43428021885dfd1eba434');
INSERT INTO node_status_history VALUES(3,1,1796595806088145000,1,1796595806088,'v0.0.642','192.0.2.11','',X'0a0b080910021888dfd1eba434120d080110011888dfd1eba43428021888dfd1eba434');
INSERT INTO node_status_history VALUES(4,1,1796595806088702000,1,1796595806088,'v0.0.642','192.0.2.12','',X'0a0b080b10031888dfd1eba434120d080110011888dfd1eba43428021888dfd1eba434');
INSERT INTO node_status_history VALUES(4,2,1796595806093640000,0,0,'','','',X'0a0b08131004188ddfd1eba434120d08011002188ddfd1eba43428011888dfd1eba434');
INSERT INTO node_status_history VALUES(2,2,1796595806097521000,1,1796595806085,'v0.0.643','192.0.2.10','containerd 1.7',X'0a0b081710071891dfd1eba434120d080110021891dfd1eba43428021885dfd1eba434');
CREATE TABLE scheduled_instances (
    id                      INTEGER PRIMARY KEY,
    deployment_id           INTEGER NOT NULL,
    deployment_version      INTEGER NOT NULL,  -- pinned deployment_versions row
    node_id                 INTEGER NOT NULL,
    instance_ordinal        INTEGER NOT NULL,
    state                   INTEGER NOT NULL,  -- InstanceTarget
    in_view                 INTEGER NOT NULL DEFAULT 1,  -- 0 once the instance left the view state
    metadata                BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO scheduled_instances VALUES(1,1,1,1,0,1,1,X'0a0b080f1016188adfd1eba434120d08011002188adfd1eba43428021883dfd1eba434');
INSERT INTO scheduled_instances VALUES(2,2,1,1,0,1,1,X'0a0b08101018188bdfd1eba434120d08011002188bdfd1eba43428021884dfd1eba434');
INSERT INTO scheduled_instances VALUES(3,3,1,2,0,1,1,X'0a0b0811101a188cdfd1eba434120d08011002188cdfd1eba43428021886dfd1eba434');
INSERT INTO scheduled_instances VALUES(4,4,1,2,0,1,1,X'0a0b0812101c188cdfd1eba434120d08011002188cdfd1eba43428021887dfd1eba434');
INSERT INTO scheduled_instances VALUES(5,5,1,4,0,2,0,X'0a0b0813101d188ddfd1eba434120d08011002188ddfd1eba43428011889dfd1eba434');
INSERT INTO scheduled_instances VALUES(6,6,1,4,0,2,0,X'0a0b0813101d188ddfd1eba434120d08011002188ddfd1eba4342801188adfd1eba434');
INSERT INTO scheduled_instances VALUES(7,7,1,2,0,0,1,X'0a0b0814101f188edfd1eba434120d08011001188edfd1eba4342802188edfd1eba434');
CREATE TABLE scheduled_instance_status (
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
    metadata                BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO scheduled_instance_status VALUES(1,1000000000,NULL,0,0,NULL,NULL,NULL,NULL,NULL,X'',NULL,0,X'0a0b08151005188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
INSERT INTO scheduled_instance_status VALUES(2,1000000000,NULL,0,0,NULL,NULL,NULL,NULL,NULL,X'',NULL,0,X'0a0b08151005188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
INSERT INTO scheduled_instance_status VALUES(7,2000000000,NULL,0,0,NULL,NULL,NULL,NULL,NULL,X'',NULL,0,X'0a0b081610061890dfd1eba434120d080210011890dfd1eba43428021890dfd1eba434');
CREATE TABLE scheduled_instance_status_history (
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
    metadata                BLOB    NOT NULL,  -- WriteMetadata of the write that made the status
    PRIMARY KEY (scheduled_instance_id, n)
);
INSERT INTO scheduled_instance_status_history VALUES(1,1,1000000000,NULL,0,0,NULL,NULL,NULL,NULL,NULL,X'',NULL,0,X'0a0b08151005188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
INSERT INTO scheduled_instance_status_history VALUES(2,1,1000000000,NULL,0,0,NULL,NULL,NULL,NULL,NULL,X'',NULL,0,X'0a0b08151005188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
INSERT INTO scheduled_instance_status_history VALUES(7,1,2000000000,NULL,0,0,NULL,NULL,NULL,NULL,NULL,X'',NULL,0,X'0a0b081610061890dfd1eba434120d080210011890dfd1eba43428021890dfd1eba434');
CREATE TABLE secret_keyslots (
    id          INTEGER PRIMARY KEY,
    kind        INTEGER NOT NULL,
    node_id     INTEGER NOT NULL,   -- machine slots: the node whose machine key wraps the SMK; 0 for the recovery slot
    smk_version INTEGER NOT NULL,   -- which SMK generation this wraps
    wrapped_smk BLOB    NOT NULL,   -- SMK sealed under this slot's KEK
    nonce       BLOB    NOT NULL,   -- AEAD nonce for wrapped_smk
    kdf_salt    BLOB,               -- Argon2id salt (recovery slot only)
    metadata    BLOB    NOT NULL,  -- WriteMetadata of the last write
    UNIQUE (kind, node_id)
);
CREATE TABLE space_domain_policies (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    metadata     BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO space_domain_policies VALUES(1,X'121764656661756c745f696e67726573735f646f6d61696e73220e0a020a0012080a02120012021200',X'0a0b0801100118ffded1eba434120b100118ffded1eba434280318ffded1eba434');
CREATE TABLE spaces (
    id         INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 65535),
    name       TEXT    NOT NULL DEFAULT '',
    metadata   BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO spaces VALUES(0,'_system',X'0a0b0801100118ffded1eba434120b100118ffded1eba434280318ffded1eba434');
INSERT INTO spaces VALUES(1,'global',X'0a0b0801100118ffded1eba434120b100118ffded1eba434280318ffded1eba434');
INSERT INTO spaces VALUES(2,'staging',X'0a0b08151020188fdfd1eba434120d08011001188fdfd1eba4342802188fdfd1eba434');
CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL,   -- '' on a user of an earlier release that never chose one
    email         TEXT    NOT NULL DEFAULT '',
    password_hash TEXT    NOT NULL DEFAULT '',  -- Argon2id; '' while no password is set
    status        INTEGER NOT NULL,   -- UserStatus
    invite        INTEGER NOT NULL DEFAULT 0,   -- the invite the user followed; 0 when none
    data_blob     BLOB    NOT NULL,   -- UserAuthentication: WebAuthn id and credentials
    metadata      BLOB    NOT NULL  -- WriteMetadata of the last write
);
INSERT INTO users VALUES(1,'admin','','',1,0,X'',X'0a0b080210021883dfd1eba434120d080110011883dfd1eba43428021883dfd1eba434');
CREATE TABLE user_invites (
    id        INTEGER PRIMARY KEY,
    data_blob BLOB    NOT NULL,   -- UserInvite
    metadata  BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE user_recoveries (
    id        INTEGER PRIMARY KEY,
    user_id   INTEGER NOT NULL,
    data_blob BLOB    NOT NULL,   -- UserRecovery
    metadata  BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE agent_sessions (
    id                 INTEGER PRIMARY KEY,
    session_id         TEXT    NOT NULL UNIQUE,  -- the id inside the a_ token
    user_id            INTEGER NOT NULL,
    created_at         INTEGER NOT NULL,   -- epoch s
    expires_at         INTEGER NOT NULL,   -- epoch s; 0 until the token is minted
    token_hash         BLOB    NOT NULL,   -- SHA-256; the plaintext is never stored
    token_prefix       TEXT    NOT NULL,
    status             INTEGER NOT NULL,   -- AgentSessionStatus
    requesting_address TEXT    NOT NULL,
    approval_code      TEXT    NOT NULL,
    approved_at        INTEGER NOT NULL,   -- epoch s
    metadata           BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE user_sessions (
    id                 INTEGER PRIMARY KEY,
    session_id         TEXT    NOT NULL UNIQUE,  -- the id inside the u_ token
    user_id            INTEGER NOT NULL,
    created_at         INTEGER NOT NULL,   -- epoch s
    expires_at         INTEGER NOT NULL,   -- epoch s
    token_hash         BLOB    NOT NULL,   -- SHA-256; the plaintext is never stored
    revoked_at         INTEGER NOT NULL,   -- epoch s; 0 while live
    requesting_address TEXT    NOT NULL,
    user_agent         TEXT    NOT NULL,
    metadata           BLOB    NOT NULL  -- WriteMetadata of the last write
);
CREATE TABLE entity_ids (
    entity_type INTEGER PRIMARY KEY,
    next        INTEGER NOT NULL
);
INSERT INTO entity_ids VALUES(1,8);
INSERT INTO entity_ids VALUES(2,8);
INSERT INTO entity_ids VALUES(3,5);
INSERT INTO entity_ids VALUES(7,3);
INSERT INTO entity_ids VALUES(8,3);
INSERT INTO entity_ids VALUES(9,2);
INSERT INTO entity_ids VALUES(13,2);
INSERT INTO entity_ids VALUES(22,2);
INSERT INTO entity_ids VALUES(23,3);
INSERT INTO entity_ids VALUES(24,4);
CREATE TABLE pruned_counts (
    entity_type INTEGER PRIMARY KEY,
    entities    INTEGER NOT NULL DEFAULT 0,
    versions    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE log_size (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    bytes INTEGER NOT NULL
);
INSERT INTO log_size VALUES(1,6724);
CREATE TABLE value_directories (
    id           INTEGER PRIMARY KEY,
    space_id     INTEGER NOT NULL,
    parent_id    INTEGER NOT NULL,  -- 0 = the implicit root
    key          TEXT    NOT NULL,
    metadata     BLOB    NOT NULL   -- WriteMetadata of the last write
);
CREATE TABLE secrets (
    id            INTEGER PRIMARY KEY,
    space_id      INTEGER NOT NULL,
    directory_id  INTEGER NOT NULL,  -- 0 = the implicit root
    key           TEXT    NOT NULL,
    value_version INTEGER NOT NULL,
    metadata      BLOB    NOT NULL   -- WriteMetadata of the last write
);
CREATE TABLE secret_versions (
    secret_id     INTEGER NOT NULL,
    value_version INTEGER NOT NULL,
    smk_version   INTEGER NOT NULL,  -- SMK generation the value is sealed under
    ciphertext    BLOB    NOT NULL,
    nonce         BLOB    NOT NULL,
    metadata      BLOB    NOT NULL,  -- WriteMetadata of the write that made the version
    PRIMARY KEY (secret_id, value_version)
);
CREATE TABLE configs (
    id            INTEGER PRIMARY KEY,
    space_id      INTEGER NOT NULL,
    directory_id  INTEGER NOT NULL,  -- 0 = the implicit root
    key           TEXT    NOT NULL,
    value_version INTEGER NOT NULL,
    metadata      BLOB    NOT NULL   -- WriteMetadata of the last write
);
CREATE TABLE config_versions (
    config_id     INTEGER NOT NULL,
    value_version INTEGER NOT NULL,
    value         TEXT    NOT NULL,
    metadata      BLOB    NOT NULL,  -- WriteMetadata of the write that made the version
    PRIMARY KEY (config_id, value_version)
);
CREATE TABLE value_keys (
    space_id  INTEGER NOT NULL,
    parent_id INTEGER NOT NULL,  -- 0 = the implicit root
    key       TEXT    NOT NULL,
    kind      INTEGER NOT NULL,
    id        INTEGER NOT NULL
);
CREATE TABLE blocks (
    block_seq          INTEGER PRIMARY KEY,
    epoch              INTEGER NOT NULL,
    core_write_seq     INTEGER NOT NULL,  -- the seal: the head of each stream after the block
    core_hash          BLOB    NOT NULL,
    reported_write_seq INTEGER NOT NULL,
    reported_hash      BLOB    NOT NULL
);
INSERT INTO blocks VALUES(1,1,1,X'3af88cbb5fc44977d0a91dae6c3945257c0212577db94ce767009e6bb482a8ba',0,X'0000000000000000000000000000000000000000000000000000000000000000');
INSERT INTO blocks VALUES(2,1,2,X'7b31ad72ca3882130163becc3a84a07392390c155e42803fc2a401bb3ce56960',0,X'0000000000000000000000000000000000000000000000000000000000000000');
INSERT INTO blocks VALUES(3,1,4,X'a68dfacb651969065dcda6dfd88cd608b48ec735d9f2e1629d59a2947e6ff59f',0,X'0000000000000000000000000000000000000000000000000000000000000000');
INSERT INTO blocks VALUES(4,1,6,X'd66c26ca131331ecbd6c5f31a2cda0df30c18357689a56fa946a817fefa0dc01',0,X'0000000000000000000000000000000000000000000000000000000000000000');
INSERT INTO blocks VALUES(5,1,7,X'fa568821ed96d8376634897c2a52c604e50bda04e7792b49b03da3245ff8a66e',1,X'e0a3d8a467502973580eb5c17323ceee0fff9316a7e91f2d7f17adfadd04e09f');
INSERT INTO blocks VALUES(6,1,8,X'd5547a4655ad1a94ed6254e967b82bd136a77ad55e1be8ae5f7291205eb93509',1,X'e0a3d8a467502973580eb5c17323ceee0fff9316a7e91f2d7f17adfadd04e09f');
INSERT INTO blocks VALUES(7,1,10,X'6a8c891cb2f21b5a909ae33bb71350c9772ae6ecf5b3e26d79f69681c05ea8f7',1,X'e0a3d8a467502973580eb5c17323ceee0fff9316a7e91f2d7f17adfadd04e09f');
INSERT INTO blocks VALUES(8,1,12,X'f10926721c4ef431b1c66d3b93b51a3ee5c725b8ab8610d68e28c1f08f31ecb6',1,X'e0a3d8a467502973580eb5c17323ceee0fff9316a7e91f2d7f17adfadd04e09f');
INSERT INTO blocks VALUES(9,1,13,X'078d362903f760b8d1411113f6214aa054b5abcb9f3be457c62c9368d090e389',2,X'67d52c259a42c3377938c902067ee83c9fb826a099728cd79dd2b649b154b644');
INSERT INTO blocks VALUES(10,1,14,X'6eba950dbedae20a5a4f5ff868a7ec757c99c0aa984ea518420793713e272dc5',2,X'67d52c259a42c3377938c902067ee83c9fb826a099728cd79dd2b649b154b644');
INSERT INTO blocks VALUES(11,1,15,X'e7e826c0acb7c1be41fc5cd5b5b847af8c3b42384474aa890f6b7e440db25da3',3,X'a7eada95c4a92314bd815e5a27189670106cc269d32fa3044256a4c7c0c1cf49');
INSERT INTO blocks VALUES(12,1,16,X'85d2cb5c3f7ee1a41d4fbdb8ef183b342aae41865fc994296ec5e20d76123055',3,X'a7eada95c4a92314bd815e5a27189670106cc269d32fa3044256a4c7c0c1cf49');
INSERT INTO blocks VALUES(13,1,18,X'cd3ca0827dc72b91f7f2caf74694ce2d84a39d54221a500cae399b7313e775b0',3,X'a7eada95c4a92314bd815e5a27189670106cc269d32fa3044256a4c7c0c1cf49');
INSERT INTO blocks VALUES(14,1,20,X'5a2350f8436866c945b7f38223f5ae8ced90aff4e3f9ca2fa42b32e140e5316f',3,X'a7eada95c4a92314bd815e5a27189670106cc269d32fa3044256a4c7c0c1cf49');
INSERT INTO blocks VALUES(15,1,22,X'74ae867703d4cc0204e1890e98dc96d612dfa77fa5fd2bda455fe835c363ce8e',3,X'a7eada95c4a92314bd815e5a27189670106cc269d32fa3044256a4c7c0c1cf49');
INSERT INTO blocks VALUES(16,1,24,X'57049c16a3c9950d2712bfc9e417341293fcbe0670c95a2c2c892852a94e5f7f',3,X'a7eada95c4a92314bd815e5a27189670106cc269d32fa3044256a4c7c0c1cf49');
INSERT INTO blocks VALUES(17,1,26,X'a20ec26aafab7aa662d8e96453362ede594bdcbec6064dca833cdf321378cfc8',3,X'a7eada95c4a92314bd815e5a27189670106cc269d32fa3044256a4c7c0c1cf49');
INSERT INTO blocks VALUES(18,1,28,X'eb30f1de09ab79fc0c7385f71ab6a7619461c9816f21bbfa0c8858fad53a7422',3,X'a7eada95c4a92314bd815e5a27189670106cc269d32fa3044256a4c7c0c1cf49');
INSERT INTO blocks VALUES(19,1,29,X'950642e9881d3f469c61b0b22194aa89f8d3bffd2bbbe25cb301aa7bdfa14965',4,X'70ecf08892f203ca5e569e6e7b4bd0acbe33cea0a3981b029e1bba600e6b0132');
INSERT INTO blocks VALUES(20,1,31,X'ecea38beca1dec6eb7701b008b7dadafa551f1bc078445a9c4320e0cbcda238a',4,X'70ecf08892f203ca5e569e6e7b4bd0acbe33cea0a3981b029e1bba600e6b0132');
INSERT INTO blocks VALUES(21,1,32,X'b7c6e348394cd9fb16f49cd9f78ff8cb402bcd43fca643793c4b7de7a63d2410',5,X'b0d594fb04cb36c5294c0555f45857f755d103fa579d5a71a9be7e64b766c825');
INSERT INTO blocks VALUES(22,1,32,X'b7c6e348394cd9fb16f49cd9f78ff8cb402bcd43fca643793c4b7de7a63d2410',6,X'09bca92807e2a4362bb3a4cc1f50ba7516cd706786240d37b64ccea8acfc0927');
INSERT INTO blocks VALUES(23,1,32,X'b7c6e348394cd9fb16f49cd9f78ff8cb402bcd43fca643793c4b7de7a63d2410',7,X'e791c6607bd177777196637a611d97b37971dd99e577c34792f94c51b5f7b71c');
CREATE TABLE core_write_events (
    write_seq    INTEGER PRIMARY KEY,  -- the number of the event in its stream
    block_seq    INTEGER NOT NULL,
    time         INTEGER NOT NULL,     -- the leader's clock, epoch ms
    author_kind  INTEGER NOT NULL,     -- AuthorKind value
    author       INTEGER NOT NULL,     -- the id of the user or the node. 0 for the root key
    session_kind INTEGER NOT NULL,     -- 0 for a write made in no session / 1 user session / 2 agent session
    session_id   INTEGER NOT NULL,     -- 0 where the session is not recorded
    author_time  INTEGER NOT NULL,     -- the author's clock, epoch ms
    operation_group INTEGER NOT NULL DEFAULT 0  -- OperationGroup value. 0 where no group is stated
);
INSERT INTO core_write_events VALUES(1,1,1796595806079,3,0,0,0,1796595806079,0);
INSERT INTO core_write_events VALUES(2,2,1796595806083,2,1,0,0,1796595806083,0);
INSERT INTO core_write_events VALUES(3,3,1796595806083,2,1,0,0,1796595806083,0);
INSERT INTO core_write_events VALUES(4,3,1796595806083,2,1,0,0,1796595806083,0);
INSERT INTO core_write_events VALUES(5,4,1796595806084,2,1,0,0,1796595806084,0);
INSERT INTO core_write_events VALUES(6,4,1796595806084,2,1,0,0,1796595806084,0);
INSERT INTO core_write_events VALUES(7,5,1796595806085,2,1,0,0,1796595806085,0);
INSERT INTO core_write_events VALUES(8,6,1796595806086,1,1,0,0,1796595806086,0);
INSERT INTO core_write_events VALUES(9,7,1796595806086,2,1,0,0,1796595806086,0);
INSERT INTO core_write_events VALUES(10,7,1796595806086,2,1,0,0,1796595806086,0);
INSERT INTO core_write_events VALUES(11,8,1796595806087,2,1,0,0,1796595806087,0);
INSERT INTO core_write_events VALUES(12,8,1796595806087,2,1,0,0,1796595806087,0);
INSERT INTO core_write_events VALUES(13,9,1796595806088,2,1,0,0,1796595806088,0);
INSERT INTO core_write_events VALUES(14,10,1796595806088,2,1,0,0,1796595806088,0);
INSERT INTO core_write_events VALUES(15,11,1796595806088,2,1,0,0,1796595806088,0);
INSERT INTO core_write_events VALUES(16,12,1796595806089,1,1,0,0,1796595806089,0);
INSERT INTO core_write_events VALUES(17,13,1796595806089,2,1,0,0,1796595806089,0);
INSERT INTO core_write_events VALUES(18,13,1796595806089,2,1,0,0,1796595806089,0);
INSERT INTO core_write_events VALUES(19,14,1796595806090,2,1,0,0,1796595806090,0);
INSERT INTO core_write_events VALUES(20,14,1796595806090,2,1,0,0,1796595806090,0);
INSERT INTO core_write_events VALUES(21,15,1796595806090,1,1,0,0,1796595806090,0);
INSERT INTO core_write_events VALUES(22,15,1796595806090,2,1,0,0,1796595806090,0);
INSERT INTO core_write_events VALUES(23,16,1796595806091,1,1,0,0,1796595806091,0);
INSERT INTO core_write_events VALUES(24,16,1796595806091,2,1,0,0,1796595806091,0);
INSERT INTO core_write_events VALUES(25,17,1796595806092,1,1,0,0,1796595806092,0);
INSERT INTO core_write_events VALUES(26,17,1796595806092,2,1,0,0,1796595806092,0);
INSERT INTO core_write_events VALUES(27,18,1796595806092,1,1,0,0,1796595806092,0);
INSERT INTO core_write_events VALUES(28,18,1796595806092,2,1,0,0,1796595806092,0);
INSERT INTO core_write_events VALUES(29,19,1796595806093,1,1,0,0,1796595806093,0);
INSERT INTO core_write_events VALUES(30,20,1796595806094,1,1,0,0,1796595806094,0);
INSERT INTO core_write_events VALUES(31,20,1796595806094,2,1,0,0,1796595806094,0);
INSERT INTO core_write_events VALUES(32,21,1796595806095,2,1,0,0,1796595806095,0);
CREATE TABLE core_write_event_mutations (
    write_seq   INTEGER NOT NULL,
    idx         INTEGER NOT NULL,
    entity_type INTEGER NOT NULL,  -- CoreEntityType value
    entity_id   INTEGER NOT NULL,
    kind        INTEGER NOT NULL,  -- MutationKind value: 1 create / 2 update / 3 delete / 5 clone
    version     INTEGER NOT NULL,  -- the version the write makes
    source_id   INTEGER NOT NULL,  -- a clone alone: the entity it is made from
    payload     BLOB,              -- encoded CoreEntity, NULL for a delete
    PRIMARY KEY (write_seq, idx)
);
INSERT INTO core_write_event_mutations VALUES(1,0,8,0,1,1,0,X'420912075f73797374656d');
INSERT INTO core_write_event_mutations VALUES(1,1,8,1,1,1,0,X'420a08011206676c6f62616c');
INSERT INTO core_write_event_mutations VALUES(1,2,23,1,1,1,0,X'ba01310801121173797374656d5f6576657279776865726520012a02120032140a020a00120e0a050a030a010112050a030a0100');
INSERT INTO core_write_event_mutations VALUES(1,3,23,2,1,1,0,X'ba013208021215616c6c5f7370616365735f6576657279776865726520022a02120032110a020a00120b0a050a030a010112021200');
INSERT INTO core_write_event_mutations VALUES(1,4,22,1,1,1,0,X'b2012b0801121764656661756c745f696e67726573735f646f6d61696e73220e0a020a0012080a02120012021200');
INSERT INTO core_write_event_mutations VALUES(1,5,3,1,1,1,0,X'1a2e0801100422130a077072696d61727912010020ffded1eba4342a130a077072696d61727912080a060a04c0000201');
INSERT INTO core_write_event_mutations VALUES(2,0,9,1,1,1,0,X'4a0d0801120561646d696e1a003801');
INSERT INTO core_write_event_mutations VALUES(3,0,1,1,1,1,0,X'0a430801120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634312001120208022a09080112050a030a0101');
INSERT INTO core_write_event_mutations VALUES(4,0,2,1,1,1,0,X'120a08011001320408011001');
INSERT INTO core_write_event_mutations VALUES(5,0,1,2,1,1,0,X'0aac010802120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634312001120208012a09080112050a030a0101');
INSERT INTO core_write_event_mutations VALUES(6,0,2,2,1,1,0,X'120a08021001320408021001');
INSERT INTO core_write_event_mutations VALUES(7,0,3,2,1,1,0,X'1a4f080210011885dfd1eba434220d0a08776f726b65722d611201012a2c0a08776f726b65722d6112080a060a04c000020a1a0c6b65792d776f726b65722d6122080a060a04c000020a3085dfd1eba434');
INSERT INTO core_write_event_mutations VALUES(8,0,3,2,2,2,0,X'1a4f0802100422140a08776f726b65722d611201012086dfd1eba4342a2c0a08776f726b65722d6112080a060a04c000020a1a0c6b65792d776f726b65722d6122080a060a04c000020a3085dfd1eba434');
INSERT INTO core_write_event_mutations VALUES(9,0,1,3,1,1,0,X'0a430803120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634322001120208022a09080112050a030a0102');
INSERT INTO core_write_event_mutations VALUES(10,0,2,3,1,1,0,X'120a08031002320408031001');
INSERT INTO core_write_event_mutations VALUES(11,0,1,4,1,1,0,X'0aac010804120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634322001120208012a09080112050a030a0102');
INSERT INTO core_write_event_mutations VALUES(12,0,2,4,1,1,0,X'120a08041002320408041001');
INSERT INTO core_write_event_mutations VALUES(13,0,3,3,1,1,0,X'1a4f080310011888dfd1eba434220d0a08776f726b65722d621201012a2c0a08776f726b65722d6212080a060a04c000020b1a0c6b65792d776f726b65722d6222080a060a04c000020b3088dfd1eba434');
INSERT INTO core_write_event_mutations VALUES(14,0,3,3,2,2,0,X'1a4808031003220d0a08776f726b65722d621201012a2c0a08776f726b65722d6212080a060a04c000020b1a0c6b65792d776f726b65722d6222080a060a04c000020b3088dfd1eba434');
INSERT INTO core_write_event_mutations VALUES(15,0,3,4,1,1,0,X'1a4f080410011888dfd1eba434220d0a08776f726b65722d631201012a2c0a08776f726b65722d6312080a060a04c000020c1a0c6b65792d776f726b65722d6322080a060a04c000020c3088dfd1eba434');
INSERT INTO core_write_event_mutations VALUES(16,0,3,4,2,2,0,X'1a4f0804100422140a08776f726b65722d631201012089dfd1eba4342a2c0a08776f726b65722d6312080a060a04c000020c1a0c6b65792d776f726b65722d6322080a060a04c000020c3088dfd1eba434');
INSERT INTO core_write_event_mutations VALUES(17,0,1,5,1,1,0,X'0a430805120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634322001120208022a09080112050a030a0104');
INSERT INTO core_write_event_mutations VALUES(18,0,2,5,1,1,0,X'120a08051004320408051001');
INSERT INTO core_write_event_mutations VALUES(19,0,1,6,1,1,0,X'0aac010806120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634322001120208012a09080112050a030a0104');
INSERT INTO core_write_event_mutations VALUES(20,0,2,6,1,1,0,X'120a08061004320408061001');
INSERT INTO core_write_event_mutations VALUES(21,0,1,1,2,2,0,X'0a430801120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634332001120208022a09080112050a030a0101');
INSERT INTO core_write_event_mutations VALUES(22,0,2,1,2,2,0,X'120c080110012001320408011001');
INSERT INTO core_write_event_mutations VALUES(23,0,1,2,2,2,0,X'0aac010802120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634332001120208012a09080112050a030a0101');
INSERT INTO core_write_event_mutations VALUES(24,0,2,2,2,2,0,X'120c080210012001320408021001');
INSERT INTO core_write_event_mutations VALUES(25,0,1,3,2,2,0,X'0a430803120a6f70656e6465706c6f7922280a220a200a0e120c0a0a6f70656e6465706c6f7912022a001a0876302e302e3634332001120208022a09080112050a030a0102');
INSERT INTO core_write_event_mutations VALUES(26,0,2,3,2,2,0,X'120c080310022001320408031001');
INSERT INTO core_write_event_mutations VALUES(27,0,1,4,2,2,0,X'0aac010804120e6f70656e6465706c6f792d6e6574228c010a85010a82010a1212100a0e6f70656e6465706c6f792d6e657412601a0b2f6f70656e6465706c6f791a0964617461706c616e652a0210013a3e0a1c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f7879121c2f7661722f6c69622f6f70656e6465706c6f792f6e657470726f78791802508080041a0876302e302e3634332001120208012a09080112050a030a0102');
INSERT INTO core_write_event_mutations VALUES(28,0,2,4,2,2,0,X'120c080410022001320408041001');
INSERT INTO core_write_event_mutations VALUES(29,0,1,5,3,2,0,NULL);
INSERT INTO core_write_event_mutations VALUES(29,1,1,6,3,2,0,NULL);
INSERT INTO core_write_event_mutations VALUES(29,2,2,5,2,2,0,X'120c080510042002320408051001');
INSERT INTO core_write_event_mutations VALUES(29,3,2,6,2,2,0,X'120c080610042002320408061001');
INSERT INTO core_write_event_mutations VALUES(29,4,3,4,2,3,0,X'1a4f0804100822140a08776f726b65722d631201012089dfd1eba4342a2c0a08776f726b65722d6312080a060a04c000020c1a0c6b65792d776f726b65722d6322080a060a04c000020c3088dfd1eba434');
INSERT INTO core_write_event_mutations VALUES(30,0,1,7,1,1,0,X'0a3b08071203776562180122250a1f0a1d0a0f120d0a0b6578616d706c652f61707012080a04313030302a002001120208022a09080112050a030a0102');
INSERT INTO core_write_event_mutations VALUES(31,0,2,7,1,1,0,X'120a08071002320408071001');
INSERT INTO core_write_event_mutations VALUES(32,0,8,2,1,1,0,X'420b0802120773746167696e67');
INSERT INTO core_write_event_mutations VALUES(32,1,13,1,1,1,0,X'6a450801120e6c6f6773206f662061206e6f64652a050a030a0101322a0a280a020a0012220a050a030a0105120212001a050a030a0102220e0a0c0a040a0210040a040a021007');
INSERT INTO core_write_event_mutations VALUES(32,2,7,1,1,1,0,X'3a14080110011a060a040a02080122060a0412020804');
INSERT INTO core_write_event_mutations VALUES(32,3,7,2,1,1,0,X'3a14080210011a060a040a02080122060a040a020802');
CREATE TABLE reported_write_events (
    write_seq    INTEGER PRIMARY KEY,
    block_seq    INTEGER NOT NULL,
    time         INTEGER NOT NULL,
    author_kind  INTEGER NOT NULL,
    author       INTEGER NOT NULL,
    session_kind INTEGER NOT NULL,
    session_id   INTEGER NOT NULL,
    author_time  INTEGER NOT NULL,
    operation_group INTEGER NOT NULL DEFAULT 0
);
INSERT INTO reported_write_events VALUES(1,5,1796595806085,2,1,0,0,1796595806085,0);
INSERT INTO reported_write_events VALUES(2,9,1796595806088,2,1,0,0,1796595806088,0);
INSERT INTO reported_write_events VALUES(3,11,1796595806088,2,1,0,0,1796595806088,0);
INSERT INTO reported_write_events VALUES(4,19,1796595806093,1,1,0,0,1796595806093,0);
INSERT INTO reported_write_events VALUES(5,21,1796595806095,2,1,0,0,1796595806095,0);
INSERT INTO reported_write_events VALUES(6,22,1796595806096,2,2,0,0,1796595806096,0);
INSERT INTO reported_write_events VALUES(7,23,1796595806097,2,1,0,0,1796595806097,0);
CREATE TABLE reported_write_event_mutations (
    write_seq   INTEGER NOT NULL,
    idx         INTEGER NOT NULL,
    entity_type INTEGER NOT NULL,
    entity_id   INTEGER NOT NULL,
    kind        INTEGER NOT NULL,
    version     INTEGER NOT NULL,  -- 0: a write to this stream states none
    source_id   INTEGER NOT NULL,
    payload     BLOB,
    PRIMARY KEY (write_seq, idx)
);
INSERT INTO reported_write_event_mutations VALUES(1,0,17,2,1,1,0,X'8a012e0802120b08dec0d7d80610b88b862918012085dfd1eba4342a0a3139322e302e322e3130320876302e302e363432');
INSERT INTO reported_write_event_mutations VALUES(2,0,17,3,1,1,0,X'8a012e0803120b08dec0d7d80610e8f8832a18012088dfd1eba4342a0a3139322e302e322e3131320876302e302e363432');
INSERT INTO reported_write_event_mutations VALUES(3,0,17,4,1,1,0,X'8a012e0804120b08dec0d7d80610b0f8a52a18012088dfd1eba4342a0a3139322e302e322e3132320876302e302e363432');
INSERT INTO reported_write_event_mutations VALUES(4,0,17,4,2,2,0,X'8a010f0804120b08dec0d7d80610c0aad32c');
INSERT INTO reported_write_event_mutations VALUES(5,0,24,1,1,1,0,X'c2013a0801180220a09c012801300138014002480350045a20000000000000000000000000000000000000000000000000000000000000000062020801');
INSERT INTO reported_write_event_mutations VALUES(5,1,24,2,1,1,0,X'c2013c08021004180220a09c012801300238014002480350045a20000000000000000000000000000000000000000000000000000000000000000062020801');
INSERT INTO reported_write_event_mutations VALUES(5,2,24,3,1,1,0,X'c2013c08031007180220a09c012801300338014002480350045a20000000000000000000000000000000000000000000000000000000000000000062020801');
INSERT INTO reported_write_event_mutations VALUES(5,3,16,1,1,1,0,X'820106080112020801');
INSERT INTO reported_write_event_mutations VALUES(5,4,16,2,1,1,0,X'820106080212020801');
INSERT INTO reported_write_event_mutations VALUES(6,0,16,7,1,1,0,X'820106080712020802');
INSERT INTO reported_write_event_mutations VALUES(7,0,17,2,2,2,0,X'8a013e0802120b08dec0d7d80610e89ac02e18012085dfd1eba4342a0a3139322e302e322e3130320876302e302e3634333a0e636f6e7461696e65726420312e37');
CREATE TABLE format_version (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL
);
INSERT INTO format_version VALUES(1,6);
CREATE UNIQUE INDEX acme_issuance_attempts_one_open ON acme_issuance_attempts (hostname) WHERE open = 1;
CREATE INDEX acme_issuance_attempts_hostname ON acme_issuance_attempts (hostname, id);
CREATE INDEX idx_asset_versions_sha256 ON asset_versions (sha256);
CREATE INDEX idx_asset_versions_storage_key ON asset_versions (storage_key);
CREATE INDEX idx_asset_keys_key ON asset_keys (space_id, parent_id, key);
CREATE UNIQUE INDEX idx_asset_keys_entity ON asset_keys (kind, id);
CREATE UNIQUE INDEX idx_asset_store_sha256 ON asset_store (sha256) WHERE sha256 != '';
CREATE UNIQUE INDEX idx_log_chunks_identity ON log_chunks (node_id, deployment_id, day, file_seq);
CREATE INDEX idx_log_chunks_node_day ON log_chunks (node_id, day);
CREATE INDEX idx_log_chunks_to_archive ON log_chunks (node_id, day, id) WHERE is_local = 1 AND archive = 0;
CREATE UNIQUE INDEX idx_deployment_metrics_chunks_identity ON deployment_metrics_chunks (node_id, deployment_id, day, file_seq);
CREATE INDEX idx_deployment_metrics_chunks_node_day ON deployment_metrics_chunks (node_id, day);
CREATE INDEX idx_deployment_metrics_chunks_to_archive ON deployment_metrics_chunks (node_id, day, id) WHERE is_local = 1 AND archive = 0;
CREATE UNIQUE INDEX idx_node_metrics_chunks_identity ON node_metrics_chunks (node_id, day, file_seq);
CREATE INDEX idx_node_metrics_chunks_to_archive ON node_metrics_chunks (node_id, day, id) WHERE is_local = 1 AND archive = 0;
CREATE INDEX idx_deployment_versions_deleted
    ON deployment_versions (deployment_id) WHERE deleted = 1;
CREATE INDEX idx_scheduled_instances_deployment_ordinal
    ON scheduled_instances (deployment_id, instance_ordinal, id);
CREATE INDEX idx_scheduled_instances_node
    ON scheduled_instances (node_id);
CREATE INDEX idx_scheduled_instances_view
    ON scheduled_instances (id) WHERE in_view = 1;
CREATE INDEX idx_agent_sessions_user ON agent_sessions (user_id, created_at);
CREATE INDEX idx_user_sessions_user ON user_sessions (user_id, created_at);
CREATE INDEX idx_value_keys_key ON value_keys (space_id, parent_id, key);
CREATE UNIQUE INDEX idx_value_keys_entity ON value_keys (kind, id);
CREATE INDEX idx_core_write_events_block ON core_write_events (block_seq);
CREATE INDEX idx_core_write_event_mutations_entity ON core_write_event_mutations (entity_type, entity_id, write_seq);
CREATE INDEX idx_reported_write_events_block ON reported_write_events (block_seq);
CREATE INDEX idx_reported_write_event_mutations_entity ON reported_write_event_mutations (entity_type, entity_id, write_seq);
COMMIT;
