PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE global_seq (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    value INTEGER NOT NULL
);
INSERT INTO global_seq VALUES(1,102);
CREATE TABLE system_config (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    config_blob BLOB    NOT NULL,
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL,
    created_time INTEGER NOT NULL   -- epoch ms of the first row
);
INSERT INTO system_config VALUES(1,X'080112c0010a110a040a02080112090a070a053a3830383012230a040a02080012090a070a053a383434331a040a0208012a040a020a0032040a020a001a160a090a070a053a3734343312090a070a053a3734343422002a240a040a02080012040a020a0022040a020a002a040a020a0032040a020a003a040a020a00322a0a040a02080012040a020a0022040a020a002a040a020a0032040a020a003a040a020a0042040a0208013a0c0a040a02080012040a020800420c0a040a02080012040a020a001a0374776f2206fd0102030405',40,1796211589615,1,1796211589615);
CREATE TABLE acme_issuance_attempts (
    id           INTEGER PRIMARY KEY,
    hostname     TEXT    NOT NULL,
    open         INTEGER NOT NULL,
    data_blob    BLOB    NOT NULL,
    created_time INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL
);
INSERT INTO acme_issuance_attempts VALUES(1,'kept.test',0,X'12096b6570742e746573741801200128013201013805',1796211589611,16,1796211589611,0);
INSERT INTO acme_issuance_attempts VALUES(2,'kept.test',1,X'12096b6570742e746573741801200128013201013801',1796211589611,17,1796211589611,0);
CREATE TABLE asset_directories (
    id           INTEGER PRIMARY KEY,
    space_id     INTEGER NOT NULL,
    parent_id    INTEGER NOT NULL,  -- 0 = the implicit root
    key          TEXT    NOT NULL,
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL,
    created_time INTEGER NOT NULL,  -- epoch ms
    UNIQUE (space_id, parent_id, key)
);
INSERT INTO asset_directories VALUES(1,1,0,'dir',72,1796211589621,1,1796211589621);
CREATE TABLE assets (
    id            INTEGER PRIMARY KEY,
    space_id      INTEGER NOT NULL,
    directory_id  INTEGER NOT NULL,  -- 0 = the implicit root
    key           TEXT    NOT NULL,
    value_version INTEGER NOT NULL,
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL,
    created_time  INTEGER NOT NULL,  -- epoch ms
    UNIQUE (space_id, directory_id, key)
);
INSERT INTO assets VALUES(1,1,0,'bundle',2,69,1796211589620,0,1796211589620);
CREATE TABLE asset_versions (
    asset_id      INTEGER NOT NULL,
    value_version INTEGER NOT NULL,
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL,
    sha256        TEXT    NOT NULL,
    size_bytes    INTEGER NOT NULL,
    storage_key   TEXT    NOT NULL,  -- physical name of the content (asset_store.id)
    PRIMARY KEY (asset_id, value_version)
);
INSERT INTO asset_versions VALUES(1,1,68,1796211589620,0,'2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881',1,'01a2368d-c1f4-77a5-9bcc-757437e364de');
INSERT INTO asset_versions VALUES(1,2,69,1796211589620,0,'769a4e6d0003189c7e96c5d9b7e810a0d11c3a12832527ec94b0f86d277f51ca',2,'01a2368d-c1f4-7cec-862e-2a40274a21f3');
CREATE TABLE asset_keys (
    space_id  INTEGER NOT NULL,
    parent_id INTEGER NOT NULL,  -- 0 = the implicit root
    key       TEXT    NOT NULL,
    kind      INTEGER NOT NULL,  -- CoreEntityType value
    id        INTEGER NOT NULL,
    PRIMARY KEY (space_id, parent_id, key)
);
INSERT INTO asset_keys VALUES(1,0,'bundle',6,1);
INSERT INTO asset_keys VALUES(1,0,'dir',11,1);
CREATE TABLE asset_store (
    id            TEXT    PRIMARY KEY,         -- storage key: LargeAssetsDir/<id> locally, <s3-path>/<id> in S3
    sha256        TEXT    NOT NULL DEFAULT '', -- '' while an upload is staging
    size_bytes    INTEGER NOT NULL DEFAULT 0,
    local_status  INTEGER NOT NULL DEFAULT 0,
    remote_status INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL             -- epoch ms
);
INSERT INTO asset_store VALUES('01a2368d-c1f4-77a5-9bcc-757437e364de','2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881',1,1,0,1796211589620);
INSERT INTO asset_store VALUES('01a2368d-c1f4-7cec-862e-2a40274a21f3','769a4e6d0003189c7e96c5d9b7e810a0d11c3a12832527ec94b0f86d277f51ca',2,1,0,1796211589620);
INSERT INTO asset_store VALUES('01a2368d-c1f5-72af-a3bf-2a00e65af676','594e519ae499312b29433b7dd8a97ff068defcba9755b6d5d00e84c524d67b06',1,1,0,1796211589621);
CREATE TABLE authz_grant_templates (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL,
    builtin      INTEGER NOT NULL,
    data_blob    BLOB    NOT NULL,  -- AuthzGrantTemplateSpec
    created_time INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL
);
INSERT INTO authz_grant_templates VALUES(1,'ops',0,X'12160a020a0012100a021200120212001a02120022021200',1796211589612,20,1796211589612,1);
CREATE TABLE authz_grants (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL,
    disabled     INTEGER NOT NULL,
    builtin      INTEGER NOT NULL,  -- AuthzGrantBuiltin value
    template_id  INTEGER NOT NULL,
    data_blob    BLOB    NOT NULL,  -- AuthzGrant
    created_time INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL
);
INSERT INTO authz_grants VALUES(2,'',0,0,2,X'08022a050a030a0101320412020802',11,23,11,1);
INSERT INTO authz_grants VALUES(3,'lockdown',1,0,0,X'080312086c6f636b646f776e18012a0512030a010432100a0e0a02120012080a0012001a002200',1796211589612,24,1796211589612,1);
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
    created_time  INTEGER NOT NULL,  -- epoch ms
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL
);
INSERT INTO log_chunks VALUES(1,1,7,20000,2,1,1000,2000,10,4096,X'0101010101010101010101010101010101010101010101010101010101010101',0,1,1796211589616,1796211589615,43,1796211589617,0);
INSERT INTO log_chunks VALUES(3,2,8,20001,2,3,1000,2000,10,4096,X'0303030303030303030303030303030303030303030303030303030303030303',1,0,0,1796211589616,46,1796211589616,0);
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
    created_time  INTEGER NOT NULL,  -- epoch ms
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL
);
INSERT INTO deployment_metrics_chunks VALUES(1,1,7,20000,1,1000,2000,10,4096,X'0101010101010101010101010101010101010101010101010101010101010101',0,1,1796211589616,1796211589616,49,1796211589617,0);
INSERT INTO deployment_metrics_chunks VALUES(3,2,8,20001,3,1000,2000,10,4096,X'0303030303030303030303030303030303030303030303030303030303030303',1,0,0,1796211589617,52,1796211589617,0);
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
    created_time  INTEGER NOT NULL,  -- epoch ms
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL
);
INSERT INTO node_metrics_chunks VALUES(1,1,20000,1,1000,2000,10,4096,X'0101010101010101010101010101010101010101010101010101010101010101',0,1,1796211589616,1796211589617,55,1796211589617,0);
INSERT INTO node_metrics_chunks VALUES(3,2,20001,3,1000,2000,10,4096,X'0303030303030303030303030303030303030303030303030303030303030303',1,0,0,1796211589618,58,1796211589618,0);
CREATE TABLE deployments (
    id           INTEGER PRIMARY KEY CHECK (id BETWEEN 1 AND 16777215),
    space_id     INTEGER NOT NULL,
    name         TEXT    NOT NULL,
    version      INTEGER NOT NULL,
    created_time INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL
);
INSERT INTO deployments VALUES(2,2,'kept',2,1796211589619,65,1796211589619,0);
INSERT INTO deployments VALUES(3,2,'worker-app',1,1796211589626,91,1796211589626,0);
CREATE TABLE deployment_versions (
    deployment_id INTEGER NOT NULL,
    version       INTEGER NOT NULL,
    created_time  INTEGER NOT NULL,  -- epoch ms
    value         BLOB    NOT NULL,  -- Deployment without version, created_time
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL,
    PRIMARY KEY (deployment_id, version)
);
INSERT INTO deployment_versions VALUES(1,1,1796211589618,X'1203776562180222290a230a210a0f120d0a0b6578616d706c652f61707012080a04313030302a001a0276312001120208022a09080112050a030a0101',59,1796211589618,0);
INSERT INTO deployment_versions VALUES(2,2,1796211589619,X'12046b657074180222290a230a210a0f120d0a0b6578616d706c652f61707012080a04313030302a001a0276322001120208022a09080112050a030a0101',65,1796211589619,0);
INSERT INTO deployment_versions VALUES(3,1,1796211589626,X'120a776f726b65722d617070180222290a230a210a0f120d0a0b6578616d706c652f61707012080a04313030302a001a0276312001120208022a09080112050a030a0102',91,1796211589626,0);
CREATE TABLE network_policies (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    created_time INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL
);
INSERT INTO network_policies VALUES(2,X'10011a060a040a02080122060a040a020801',1796211589610,8,1796211589610,1);
CREATE TABLE nix_store_resets (
    id           INTEGER PRIMARY KEY,
    repo         TEXT    NOT NULL UNIQUE,
    requested_at INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL,
    created_time INTEGER NOT NULL   -- epoch ms of the first row
);
INSERT INTO nix_store_resets VALUES(1,'github.com/acme/app',2000,32,2000,1,1000);
INSERT INTO nix_store_resets VALUES(2,'github.com/acme/lib',3000,33,3000,1,3000);
CREATE TABLE node_access_policies (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    created_time INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL
);
INSERT INTO node_access_policies VALUES(1,X'121173797374656d5f6576657279776865726520012a02120032140a020a00120e0a050a030a010112050a030a0100',1796211589608,0,1796211589608,0);
INSERT INTO node_access_policies VALUES(2,X'1215616c6c5f7370616365735f6576657279776865726520022a02120032110a020a00120b0a050a030a010112021200',1796211589608,0,1796211589608,0);
INSERT INTO node_access_policies VALUES(4,X'12046b6570742a02120032110a020a00120b0a050a030a010112021200',1796211589611,14,1796211589611,1);
CREATE TABLE nodes (
    id                      INTEGER PRIMARY KEY,
    name                    TEXT    NOT NULL,
    identifier              TEXT    NOT NULL UNIQUE,
    status                  INTEGER NOT NULL,
    roles                   TEXT    NOT NULL,  -- JSON
    enrolled_time           INTEGER NOT NULL,  -- epoch ms, 0 until accept
    enrollment_requested_at INTEGER NOT NULL,  -- epoch ms, 0 outside a request
    underlay_address        TEXT    NOT NULL,
    wg_public_key           TEXT    NOT NULL,
    host_addresses          TEXT    NOT NULL,  -- JSON
    host_addresses_unknown  INTEGER NOT NULL,
    created_time            INTEGER NOT NULL,  -- epoch ms
    seq                     INTEGER NOT NULL,
    event_time              INTEGER NOT NULL,  -- epoch ms
    author                  INTEGER NOT NULL
);
INSERT INTO nodes VALUES(1,'node-a','node-a',4,'[0]',1796211589609,0,'10.0.0.1','','[]',0,1796211589609,1,1796211589609,0);
INSERT INTO nodes VALUES(2,'node-b','node-b',4,'[1]',1796211589626,0,'10.0.0.2','','[]',0,1796211589626,90,1796211589626,0);
CREATE TABLE node_status (
    node_id            INTEGER PRIMARY KEY,
    updated_at         INTEGER NOT NULL,
    is_connected       INTEGER NOT NULL,
    last_connected_at  INTEGER NOT NULL,  -- epoch ms
    opendeploy_version TEXT    NOT NULL,
    remote_address     TEXT    NOT NULL,
    runtime_versions   TEXT    NOT NULL,
    seq                INTEGER NOT NULL,
    event_time         INTEGER NOT NULL,  -- epoch ms
    author             INTEGER NOT NULL,
    created_time       INTEGER NOT NULL   -- epoch ms of the first row
);
INSERT INTO node_status VALUES(1,1796211589620362000,1,1796211589620,'','','',67,1796211589620,0,1796211589620);
INSERT INTO node_status VALUES(2,1796211589627227000,1,1796211589627,'','','',94,1796211589627,0,1796211589627);
CREATE TABLE scheduled_instances (
    id                      INTEGER PRIMARY KEY,
    deployment_id           INTEGER NOT NULL,
    deployment_version      INTEGER NOT NULL,  -- pinned deployment_versions row
    node_id                 INTEGER NOT NULL,
    instance_ordinal        INTEGER NOT NULL,
    state                   INTEGER NOT NULL,  -- InstanceTarget
    created_time            INTEGER NOT NULL,  -- epoch ms
    seq                     INTEGER NOT NULL,
    event_time              INTEGER NOT NULL,  -- epoch ms
    author                  INTEGER NOT NULL
);
INSERT INTO scheduled_instances VALUES(1,1,1,1,0,0,1796211589618,60,1796211589618,0);
INSERT INTO scheduled_instances VALUES(3,2,2,1,0,0,1796211589620,66,1796211589620,0);
INSERT INTO scheduled_instances VALUES(4,3,1,2,0,0,1796211589626,92,1796211589626,0);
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
    seq                     INTEGER NOT NULL,
    event_time              INTEGER NOT NULL,  -- epoch ms
    author                  INTEGER NOT NULL,
    created_time            INTEGER NOT NULL   -- epoch ms of the first row
);
INSERT INTO scheduled_instance_status VALUES(1,1796211589619017000,NULL,0,0,7,'',2,0,NULL,X'',NULL,61,1796211589619,0,1796211589619);
INSERT INTO scheduled_instance_status VALUES(4,1796211590627000000,NULL,0,0,NULL,'',5,2,NULL,X'',NULL,93,1796211589627,0,1796211589626);
CREATE TABLE secret_keyslots (
    id          INTEGER PRIMARY KEY,
    kind        INTEGER NOT NULL,
    node_id     INTEGER NOT NULL,   -- machine slots: the node whose machine key wraps the SMK; 0 for the recovery slot
    smk_version INTEGER NOT NULL,   -- which SMK generation this wraps
    wrapped_smk BLOB    NOT NULL,   -- SMK sealed under this slot's KEK
    nonce       BLOB    NOT NULL,   -- AEAD nonce for wrapped_smk
    kdf_salt    BLOB,               -- Argon2id salt (recovery slot only)
    seq         INTEGER NOT NULL,
    event_time  INTEGER NOT NULL,   -- epoch ms
    author      INTEGER NOT NULL,
    created_time INTEGER NOT NULL,  -- epoch ms of the first row
    UNIQUE (kind, node_id)
);
INSERT INTO secret_keyslots VALUES(1,1,1,1,X'01',X'02',NULL,34,1796211589614,7,1796211589614);
INSERT INTO secret_keyslots VALUES(3,2,0,2,X'02',X'02',X'03',37,1796211589615,7,1796211589614);
CREATE TABLE space_domain_policies (
    id           INTEGER PRIMARY KEY,
    data_blob    BLOB    NOT NULL,
    created_time INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL
);
INSERT INTO space_domain_policies VALUES(2,X'12046b657074220e0a020a0012080a02120012021200',1796211589611,11,1796211589611,1);
CREATE TABLE spaces (
    id         INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 65535),
    name       TEXT    NOT NULL DEFAULT '',
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL,  -- user id; 0 system, negative = agent of user -author
    created_time INTEGER NOT NULL   -- epoch ms of the first row
);
INSERT INTO spaces VALUES(0,'_system',0,1796211589608,0,1796211589608);
INSERT INTO spaces VALUES(1,'global',0,1796211589608,0,1796211589608);
INSERT INTO spaces VALUES(2,'team',2,1796211589609,0,1796211589609);
INSERT INTO spaces VALUES(4,'by-agent',97,1796211589627,-7,1796211589627);
INSERT INTO spaces VALUES(5,'last',98,1796211589627,0,1796211589627);
CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL,   -- '' while an invitee has not picked one
    email         TEXT    NOT NULL DEFAULT '',
    password_hash TEXT    NOT NULL DEFAULT '',  -- Argon2id; '' while no password is set
    activated_at  INTEGER NOT NULL DEFAULT 0,   -- epoch ms; 0 while pending
    data_blob     BLOB    NOT NULL,   -- UserAuthentication: WebAuthn id and credentials
    created_time INTEGER NOT NULL,   -- epoch ms; 0 predates the fact
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,   -- epoch ms
    author       INTEGER NOT NULL
);
INSERT INTO users VALUES(1,'alice','','',0,X'0a0101',1796211589610,5,1796211589610,1);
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
    seq                INTEGER NOT NULL,
    event_time         INTEGER NOT NULL,   -- epoch ms
    author             INTEGER NOT NULL
);
INSERT INTO agent_sessions VALUES(1,'agent-pending',1,1796211589613,0,X'','',1,'10.0.0.1','1234',0,25,1796211589613,0);
INSERT INTO agent_sessions VALUES(2,'agent-approved',1,1796211589613,1700100000,X'0909','a_abcd',2,'10.0.0.1','1234',1700000100,27,1796211589613,1);
CREATE TABLE user_sessions (
    id                 INTEGER PRIMARY KEY,
    session_id         TEXT    NOT NULL UNIQUE,  -- the id inside the u_ token
    user_id            INTEGER NOT NULL,   -- 0 on a ROOT session
    created_at         INTEGER NOT NULL,   -- epoch s
    expires_at         INTEGER NOT NULL,   -- epoch s
    token_hash         BLOB    NOT NULL,   -- SHA-256; the plaintext is never stored
    revoked_at         INTEGER NOT NULL,   -- epoch s; 0 while live
    kind               INTEGER NOT NULL,   -- UserSessionKind
    requesting_address TEXT    NOT NULL,
    user_agent         TEXT    NOT NULL,
    redeemed_at        INTEGER NOT NULL DEFAULT 0,  -- epoch s; LINK only, 0 while unredeemed
    opened_by          INTEGER NOT NULL DEFAULT 0,  -- the LINK session id a FULL session was redeemed from
    issued_by          INTEGER NOT NULL DEFAULT 0,  -- LINK only: the issuing user, 0 when root issued it
    seq                INTEGER NOT NULL,
    event_time         INTEGER NOT NULL,   -- epoch ms
    author             INTEGER NOT NULL
);
INSERT INTO user_sessions VALUES(1,'user-live',1,1796211589613,1700200000,X'0102',0,0,'','test',0,0,0,28,1796211589613,1);
INSERT INTO user_sessions VALUES(2,'user-revoked',2,1796211589613,1700200000,X'0102',1700000500,0,'','test',0,0,0,30,1796211589613,2);
INSERT INTO user_sessions VALUES(3,'root-one',0,1796211589627,1700200000,X'0102',1700000600,1,'','test',0,0,0,102,1796211589627,0);
INSERT INTO user_sessions VALUES(4,'link-one',1,1796211589627,1700200000,X'0102',0,2,'','test',1700000700,0,1,101,1796211589627,1);
INSERT INTO user_sessions VALUES(5,'user-redeemed',1,1796211589627,1700200000,X'0102',0,0,'','test',0,4,0,101,1796211589627,1);
CREATE TABLE entity_ids (
    entity_type INTEGER PRIMARY KEY,
    next        INTEGER NOT NULL
);
INSERT INTO entity_ids VALUES(1,4);
INSERT INTO entity_ids VALUES(2,5);
INSERT INTO entity_ids VALUES(3,3);
INSERT INTO entity_ids VALUES(4,3);
INSERT INTO entity_ids VALUES(5,5);
INSERT INTO entity_ids VALUES(6,3);
INSERT INTO entity_ids VALUES(7,3);
INSERT INTO entity_ids VALUES(8,6);
INSERT INTO entity_ids VALUES(9,2);
INSERT INTO entity_ids VALUES(10,3);
INSERT INTO entity_ids VALUES(11,3);
INSERT INTO entity_ids VALUES(12,2);
INSERT INTO entity_ids VALUES(13,4);
INSERT INTO entity_ids VALUES(15,2);
INSERT INTO entity_ids VALUES(16,5);
INSERT INTO entity_ids VALUES(17,3);
INSERT INTO entity_ids VALUES(18,3);
INSERT INTO entity_ids VALUES(19,6);
INSERT INTO entity_ids VALUES(20,3);
INSERT INTO entity_ids VALUES(21,4);
INSERT INTO entity_ids VALUES(22,3);
INSERT INTO entity_ids VALUES(23,5);
INSERT INTO entity_ids VALUES(24,4);
INSERT INTO entity_ids VALUES(25,4);
INSERT INTO entity_ids VALUES(26,4);
INSERT INTO entity_ids VALUES(27,4);
CREATE TABLE value_directories (
    id           INTEGER PRIMARY KEY,
    space_id     INTEGER NOT NULL,
    parent_id    INTEGER NOT NULL,  -- 0 = the implicit root
    key          TEXT    NOT NULL,
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL,
    created_time INTEGER NOT NULL,  -- epoch ms
    UNIQUE (space_id, parent_id, key)
);
INSERT INTO value_directories VALUES(1,1,0,'folder',85,1796211589624,1,1796211589624);
CREATE TABLE secrets (
    id            INTEGER PRIMARY KEY,
    space_id      INTEGER NOT NULL,
    directory_id  INTEGER NOT NULL,  -- 0 = the implicit root
    key           TEXT    NOT NULL,
    value_version INTEGER NOT NULL,
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL,
    created_time  INTEGER NOT NULL,  -- epoch ms
    UNIQUE (space_id, directory_id, key)
);
INSERT INTO secrets VALUES(1,1,0,'token-renamed',2,77,1796211589623,1,1796211589622);
CREATE TABLE secret_versions (
    secret_id     INTEGER NOT NULL,
    value_version INTEGER NOT NULL,
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL,
    smk_version   INTEGER NOT NULL,  -- SMK generation the value is sealed under
    ciphertext    BLOB    NOT NULL,
    nonce         BLOB    NOT NULL,
    PRIMARY KEY (secret_id, value_version)
);
INSERT INTO secret_versions VALUES(1,1,75,1796211589622,1,1,X'01',X'02');
INSERT INTO secret_versions VALUES(1,2,76,1796211589623,2,1,X'05',X'03');
CREATE TABLE configs (
    id            INTEGER PRIMARY KEY,
    space_id      INTEGER NOT NULL,
    directory_id  INTEGER NOT NULL,  -- 0 = the implicit root
    key           TEXT    NOT NULL,
    value_version INTEGER NOT NULL,
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL,
    created_time  INTEGER NOT NULL,  -- epoch ms
    UNIQUE (space_id, directory_id, key)
);
INSERT INTO configs VALUES(1,1,0,'level-renamed',2,82,1796211589624,1,1796211589623);
INSERT INTO configs VALUES(4,2,0,'moved',1,96,1796211589627,-7,1796211589627);
CREATE TABLE config_versions (
    config_id     INTEGER NOT NULL,
    value_version INTEGER NOT NULL,
    seq           INTEGER NOT NULL,
    event_time    INTEGER NOT NULL,  -- epoch ms
    author        INTEGER NOT NULL,
    value         TEXT    NOT NULL,
    PRIMARY KEY (config_id, value_version)
);
INSERT INTO config_versions VALUES(1,1,80,1796211589623,1,'one');
INSERT INTO config_versions VALUES(1,2,81,1796211589624,1,'two');
INSERT INTO config_versions VALUES(4,1,96,1796211589627,-7,'carried');
CREATE TABLE value_keys (
    space_id  INTEGER NOT NULL,
    parent_id INTEGER NOT NULL,  -- 0 = the implicit root
    key       TEXT    NOT NULL,
    kind      INTEGER NOT NULL,
    id        INTEGER NOT NULL,
    PRIMARY KEY (space_id, parent_id, key)
);
INSERT INTO value_keys VALUES(1,0,'token-renamed',4,1);
INSERT INTO value_keys VALUES(1,0,'level-renamed',5,1);
INSERT INTO value_keys VALUES(1,0,'folder',10,1);
INSERT INTO value_keys VALUES(2,0,'moved',5,4);
CREATE TABLE write_events (
    seq   INTEGER PRIMARY KEY,
    time  INTEGER NOT NULL,  -- epoch ms
    actor INTEGER NOT NULL
);
INSERT INTO write_events VALUES(0,1796211589608,0);
INSERT INTO write_events VALUES(1,1796211589609,0);
INSERT INTO write_events VALUES(2,1796211589609,0);
INSERT INTO write_events VALUES(3,1796211589609,0);
INSERT INTO write_events VALUES(4,1796211589610,0);
INSERT INTO write_events VALUES(5,1796211589610,1);
INSERT INTO write_events VALUES(6,1796211589610,1);
INSERT INTO write_events VALUES(7,1796211589610,0);
INSERT INTO write_events VALUES(8,1796211589610,1);
INSERT INTO write_events VALUES(9,1796211589610,1);
INSERT INTO write_events VALUES(10,1796211589610,0);
INSERT INTO write_events VALUES(11,1796211589611,1);
INSERT INTO write_events VALUES(12,1796211589611,1);
INSERT INTO write_events VALUES(13,1796211589611,0);
INSERT INTO write_events VALUES(14,1796211589611,1);
INSERT INTO write_events VALUES(15,1796211589611,0);
INSERT INTO write_events VALUES(16,1796211589611,0);
INSERT INTO write_events VALUES(17,1796211589611,0);
INSERT INTO write_events VALUES(18,1796211589612,0);
INSERT INTO write_events VALUES(19,1796211589612,0);
INSERT INTO write_events VALUES(20,1796211589612,1);
INSERT INTO write_events VALUES(21,10,1);
INSERT INTO write_events VALUES(22,456,0);
INSERT INTO write_events VALUES(23,11,1);
INSERT INTO write_events VALUES(24,1796211589612,1);
INSERT INTO write_events VALUES(25,1796211589613,0);
INSERT INTO write_events VALUES(26,1796211589613,0);
INSERT INTO write_events VALUES(27,1796211589613,1);
INSERT INTO write_events VALUES(28,1796211589613,1);
INSERT INTO write_events VALUES(29,1796211589613,2);
INSERT INTO write_events VALUES(30,1796211589613,2);
INSERT INTO write_events VALUES(31,1000,1);
INSERT INTO write_events VALUES(32,2000,1);
INSERT INTO write_events VALUES(33,3000,1);
INSERT INTO write_events VALUES(34,1796211589614,7);
INSERT INTO write_events VALUES(35,1796211589614,7);
INSERT INTO write_events VALUES(36,1796211589614,7);
INSERT INTO write_events VALUES(37,1796211589615,7);
INSERT INTO write_events VALUES(38,1796211589615,0);
INSERT INTO write_events VALUES(39,1796211589615,1);
INSERT INTO write_events VALUES(40,1796211589615,1);
INSERT INTO write_events VALUES(41,1796211589615,0);
INSERT INTO write_events VALUES(42,1796211589616,0);
INSERT INTO write_events VALUES(43,1796211589617,0);
INSERT INTO write_events VALUES(44,1796211589616,0);
INSERT INTO write_events VALUES(45,1796211589616,0);
INSERT INTO write_events VALUES(46,1796211589616,0);
INSERT INTO write_events VALUES(47,1796211589616,0);
INSERT INTO write_events VALUES(48,1796211589616,0);
INSERT INTO write_events VALUES(49,1796211589617,0);
INSERT INTO write_events VALUES(50,1796211589617,0);
INSERT INTO write_events VALUES(51,1796211589617,0);
INSERT INTO write_events VALUES(52,1796211589617,0);
INSERT INTO write_events VALUES(53,1796211589617,0);
INSERT INTO write_events VALUES(54,1796211589616,0);
INSERT INTO write_events VALUES(55,1796211589617,0);
INSERT INTO write_events VALUES(56,1796211589618,0);
INSERT INTO write_events VALUES(57,1796211589618,0);
INSERT INTO write_events VALUES(58,1796211589618,0);
INSERT INTO write_events VALUES(59,1796211589618,0);
INSERT INTO write_events VALUES(60,1796211589618,0);
INSERT INTO write_events VALUES(61,1796211589619,0);
INSERT INTO write_events VALUES(62,1796211589619,0);
INSERT INTO write_events VALUES(63,1796211589619,0);
INSERT INTO write_events VALUES(64,1796211589619,0);
INSERT INTO write_events VALUES(65,1796211589619,0);
INSERT INTO write_events VALUES(66,1796211589620,0);
INSERT INTO write_events VALUES(67,1796211589620,0);
INSERT INTO write_events VALUES(68,1796211589620,0);
INSERT INTO write_events VALUES(69,1796211589620,0);
INSERT INTO write_events VALUES(70,1796211589621,0);
INSERT INTO write_events VALUES(71,1796211589621,0);
INSERT INTO write_events VALUES(72,1796211589621,1);
INSERT INTO write_events VALUES(73,1796211589622,1);
INSERT INTO write_events VALUES(74,1796211589622,0);
INSERT INTO write_events VALUES(75,1796211589622,1);
INSERT INTO write_events VALUES(76,1796211589623,2);
INSERT INTO write_events VALUES(77,1796211589623,1);
INSERT INTO write_events VALUES(78,1796211589623,1);
INSERT INTO write_events VALUES(79,1796211589623,1);
INSERT INTO write_events VALUES(80,1796211589623,1);
INSERT INTO write_events VALUES(81,1796211589624,1);
INSERT INTO write_events VALUES(82,1796211589624,1);
INSERT INTO write_events VALUES(83,1796211589624,1);
INSERT INTO write_events VALUES(84,1796211589624,1);
INSERT INTO write_events VALUES(85,1796211589624,1);
INSERT INTO write_events VALUES(86,1796211589624,1);
INSERT INTO write_events VALUES(87,1796211589625,0);
INSERT INTO write_events VALUES(88,1796211589625,0);
INSERT INTO write_events VALUES(89,1796211589626,0);
INSERT INTO write_events VALUES(90,1796211589626,0);
INSERT INTO write_events VALUES(91,1796211589626,0);
INSERT INTO write_events VALUES(92,1796211589626,0);
INSERT INTO write_events VALUES(93,1796211589627,0);
INSERT INTO write_events VALUES(94,1796211589627,0);
INSERT INTO write_events VALUES(95,1796211589627,7);
INSERT INTO write_events VALUES(96,1796211589627,-7);
INSERT INTO write_events VALUES(97,1796211589627,-7);
INSERT INTO write_events VALUES(98,1796211589627,0);
INSERT INTO write_events VALUES(99,1796211589627,0);
INSERT INTO write_events VALUES(100,1796211589627,1);
INSERT INTO write_events VALUES(101,1796211589627,1);
INSERT INTO write_events VALUES(102,1796211589627,0);
CREATE TABLE write_event_mutations (
    seq         INTEGER NOT NULL REFERENCES write_events (seq),
    idx         INTEGER NOT NULL,
    entity_type INTEGER NOT NULL,  -- CoreEntityType value
    entity_id   INTEGER NOT NULL,
    op          INTEGER NOT NULL,  -- AuthzVerb value: 1 create / 2 update / 3 delete
    payload     BLOB,              -- encoded CoreEntity, NULL for a delete
    version     INTEGER,           -- deployment version carried over from before the reducer derived it. NULL on every row written since
    source_id   INTEGER,           -- on a create row: the entity a clone is made from. NULL on every other row
    PRIMARY KEY (seq, idx)
);
INSERT INTO write_event_mutations VALUES(0,0,8,0,1,X'420912075f73797374656d',NULL,NULL);
INSERT INTO write_event_mutations VALUES(0,1,8,1,1,X'420a08011206676c6f62616c',NULL,NULL);
INSERT INTO write_event_mutations VALUES(0,2,23,1,1,X'ba01310801121173797374656d5f6576657279776865726520012a02120032140a020a00120e0a050a030a010112050a030a0100',NULL,NULL);
INSERT INTO write_event_mutations VALUES(0,3,23,2,1,X'ba013208021215616c6c5f7370616365735f6576657279776865726520022a02120032110a020a00120b0a050a030a010112021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(1,0,3,1,1,X'1a2c0801100422120a066e6f64652d6112010020e983b7b4a3342a120a066e6f64652d6112080a060a040a000001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(2,0,8,2,1,X'4208080212047465616d',NULL,NULL);
INSERT INTO write_event_mutations VALUES(3,0,8,3,1,X'420d0803120964697362616e646564',NULL,NULL);
INSERT INTO write_event_mutations VALUES(4,0,8,3,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(5,0,9,1,1,X'4a0e08011205616c6963651a030a0101',NULL,NULL);
INSERT INTO write_event_mutations VALUES(6,0,7,1,1,X'3a14080110011a060a040a02080122060a040a020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(7,0,7,1,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(8,0,7,2,1,X'3a14080210011a060a040a02080122060a040a020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(9,0,22,1,1,X'b2011808011204676f6e65220e0a020a0012080a02120012021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(10,0,22,1,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(11,0,22,2,1,X'b20118080212046b657074220e0a020a0012080a02120012021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(12,0,23,3,1,X'ba011f08031204676f6e652a02120032110a020a00120b0a050a030a010112021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(13,0,23,3,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(14,0,23,4,1,X'ba011f080412046b6570742a02120032110a020a00120b0a050a030a010112021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(15,0,27,1,1,X'da0118080112096b6570742e746573741801200128013201013801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(16,0,27,1,2,X'da0118080112096b6570742e746573741801200128013201013805',NULL,NULL);
INSERT INTO write_event_mutations VALUES(17,0,27,2,1,X'da0118080212096b6570742e746573741801200128013201013801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(18,0,27,3,1,X'da011808031209676f6e652e746573741801200128013201013801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(19,0,27,3,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(20,0,12,1,1,X'6221080112036f7073221812160a020a0012100a021200120212001a02120022021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(21,0,13,1,1,X'6a0f08012a050a030a0101320412020802',NULL,NULL);
INSERT INTO write_event_mutations VALUES(22,0,13,1,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(23,0,13,2,1,X'6a0f08022a050a030a0101320412020802',NULL,NULL);
INSERT INTO write_event_mutations VALUES(24,0,13,3,1,X'6a27080312086c6f636b646f776e18012a0512030a010432100a0e0a02120012080a0012001a002200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(25,0,18,1,1,X'9201250801120d6167656e742d70656e64696e6718012001320831302e302e302e313a0431323334',NULL,NULL);
INSERT INTO write_event_mutations VALUES(26,0,18,2,1,X'9201260802120e6167656e742d617070726f76656418012001320831302e302e302e313a0431323334',NULL,NULL);
INSERT INTO write_event_mutations VALUES(27,0,18,2,2,X'9201420802120e6167656e742d617070726f7665641801200228a0dd9bffbc31320831302e302e302e313a043132333442130a0209091206615f61626364188092edaebd31',NULL,NULL);
INSERT INTO write_event_mutations VALUES(28,0,19,1,1,X'9a012008011209757365722d6c69766518012880d4c4debd314204746573744a020102',NULL,NULL);
INSERT INTO write_event_mutations VALUES(29,0,19,2,1,X'9a01230802120c757365722d7265766f6b656418022880d4c4debd314204746573744a020102',NULL,NULL);
INSERT INTO write_event_mutations VALUES(30,0,19,2,2,X'9a012a0802120c757365722d7265766f6b656418022880d4c4debd3130a092b4ffbc314204746573744a020102',NULL,NULL);
INSERT INTO write_event_mutations VALUES(31,0,20,1,1,X'a20117080112136769746875622e636f6d2f61636d652f617070',NULL,NULL);
INSERT INTO write_event_mutations VALUES(32,0,20,1,2,X'a20117080112136769746875622e636f6d2f61636d652f617070',NULL,NULL);
INSERT INTO write_event_mutations VALUES(33,0,20,2,1,X'a20117080212136769746875622e636f6d2f61636d652f6c6962',NULL,NULL);
INSERT INTO write_event_mutations VALUES(34,0,21,1,1,X'aa0110080110011a01012201022a040a020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(35,0,21,2,1,X'aa0110080210011a01012201022a040a020802',NULL,NULL);
INSERT INTO write_event_mutations VALUES(36,0,21,3,1,X'aa0111080310011a01012201022a0512030a0103',NULL,NULL);
INSERT INTO write_event_mutations VALUES(37,0,21,3,2,X'aa0111080310021a01022201022a0512030a0103',NULL,NULL);
INSERT INTO write_event_mutations VALUES(38,0,21,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(39,0,15,1,1,X'7ad201080112c0010a110a040a02080112090a070a053a3830383012230a040a02080012090a070a053a383434331a040a0208012a040a020a0032040a020a001a160a090a070a053a3734343312090a070a053a3734343422002a240a040a02080012040a020a0022040a020a002a040a020a0032040a020a003a040a020a00322a0a040a02080012040a020a0022040a020a002a040a020a0032040a020a003a040a020a0042040a0208013a0c0a040a02080012040a020800420c0a040a02080012040a020a001a036f6e652206fd0102030405',NULL,NULL);
INSERT INTO write_event_mutations VALUES(40,0,15,1,2,X'7ad201080112c0010a110a040a02080112090a070a053a3830383012230a040a02080012090a070a053a383434331a040a0208012a040a020a0032040a020a001a160a090a070a053a3734343312090a070a053a3734343422002a240a040a02080012040a020a0022040a020a002a040a020a0032040a020a003a040a020a00322a0a040a02080012040a020a0022040a020a002a040a020a0032040a020a003a040a020a0042040a0208013a0c0a040a02080012040a020800420c0a040a02080012040a020a001a0374776f2206fd0102030405',NULL,NULL);
INSERT INTO write_event_mutations VALUES(41,0,24,1,1,X'c2013f08011007180120a09c012802300138e80740d00f480a5080205a20010101010101010101010101010101010101010101010101010101010101010162020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(42,0,24,1,2,X'c2014108011007180120a09c012802300138e80740d00f480a5080205a200101010101010101010101010101010101010101010101010101010101010101620408011200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(43,0,24,1,2,X'c2013f08011007180120a09c012802300138e80740d00f480a5080205a20010101010101010101010101010101010101010101010101010101010101010162021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(44,0,24,2,1,X'c2013f08021007180120a09c012802300238e80740d00f480a5080205a20020202020202020202020202020202020202020202020202020202020202020262020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(45,0,24,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(46,0,24,3,1,X'c2013f08031008180220a19c012802300338e80740d00f480a5080205a20030303030303030303030303030303030303030303030303030303030303030362020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(47,0,25,1,1,X'ca013d08011007180120a09c01280130e80738d00f400a488020522001010101010101010101010101010101010101010101010101010101010101015a020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(48,0,25,1,2,X'ca013f08011007180120a09c01280130e80738d00f400a488020522001010101010101010101010101010101010101010101010101010101010101015a0408011200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(49,0,25,1,2,X'ca013d08011007180120a09c01280130e80738d00f400a488020522001010101010101010101010101010101010101010101010101010101010101015a021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(50,0,25,2,1,X'ca013d08021007180120a09c01280230e80738d00f400a488020522002020202020202020202020202020202020202020202020202020202020202025a020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(51,0,25,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(52,0,25,3,1,X'ca013d08031008180220a19c01280330e80738d00f400a488020522003030303030303030303030303030303030303030303030303030303030303035a020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(53,0,26,1,1,X'd2013b0801100118a09c01200128e80730d00f380a4080204a20010101010101010101010101010101010101010101010101010101010101010152020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(54,0,26,1,2,X'd2013d0801100118a09c01200128e80730d00f380a4080204a200101010101010101010101010101010101010101010101010101010101010101520408011200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(55,0,26,1,2,X'd2013b0801100118a09c01200128e80730d00f380a4080204a20010101010101010101010101010101010101010101010101010101010101010152021200',NULL,NULL);
INSERT INTO write_event_mutations VALUES(56,0,26,2,1,X'd2013b0802100118a09c01200228e80730d00f380a4080204a20020202020202020202020202020202020202020202020202020202020202020252020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(57,0,26,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(58,0,26,3,1,X'd2013b0803100218a19c01200328e80730d00f380a4080204a20030303030303030303030303030303030303030303030303030303030303030352020801',NULL,NULL);
INSERT INTO write_event_mutations VALUES(59,0,1,1,1,X'0a3f08011203776562180222290a230a210a0f120d0a0b6578616d706c652f61707012080a04313030302a001a0276312001120208022a09080112050a030a0101',NULL,NULL);
INSERT INTO write_event_mutations VALUES(60,0,2,1,1,X'120a08011001320408011001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(61,0,16,1,2,X'8201160801120c088587c0d80610a8e695a702220410072002',NULL,NULL);
INSERT INTO write_event_mutations VALUES(62,0,1,2,1,X'0a40080212046b657074180222290a230a210a0f120d0a0b6578616d706c652f61707012080a04313030302a001a0276312001120208022a09080112050a030a0101',NULL,NULL);
INSERT INTO write_event_mutations VALUES(63,0,2,2,1,X'120a08021001320408021001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(64,0,2,2,2,X'120c080210012002320408021001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(65,0,1,2,2,X'0a40080212046b657074180222290a230a210a0f120d0a0b6578616d706c652f61707012080a04313030302a001a0276322001120208022a09080112050a030a0101',NULL,NULL);
INSERT INTO write_event_mutations VALUES(66,0,2,3,1,X'120a08031001320408021002',NULL,NULL);
INSERT INTO write_event_mutations VALUES(67,0,17,1,2,X'8a01190801120c088587c0d8061090f2e7a702180120f483b7b4a334',NULL,NULL);
INSERT INTO write_event_mutations VALUES(68,0,6,1,1,X'3258080112080a0662756e646c65180120012a202d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881322430316132333638642d633166342d373761352d396263632d373537343337653336346465',NULL,NULL);
INSERT INTO write_event_mutations VALUES(69,0,6,1,2,X'3258080112080a0662756e646c65180120022a20769a4e6d0003189c7e96c5d9b7e810a0d11c3a12832527ec94b0f86d277f51ca322430316132333638642d633166342d376365632d383632652d326134303237346132316633',NULL,NULL);
INSERT INTO write_event_mutations VALUES(70,0,6,2,1,X'3256080212060a04676f6e65180120012a20594e519ae499312b29433b7dd8a97ff068defcba9755b6d5d00e84c524d67b06322430316132333638642d633166352d373261662d613362662d326130306536356166363736',NULL,NULL);
INSERT INTO write_event_mutations VALUES(71,0,6,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(72,0,11,1,1,X'5a09080110011a03646972',NULL,NULL);
INSERT INTO write_event_mutations VALUES(73,0,11,2,1,X'5a0b080210011a037375622001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(74,0,11,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(75,0,4,1,1,X'2217080112070a05746f6b656e1801220808011201011a0102',NULL,NULL);
INSERT INTO write_event_mutations VALUES(76,0,4,1,2,X'2217080112070a05746f6b656e1801220808011201051a0103',NULL,NULL);
INSERT INTO write_event_mutations VALUES(77,0,4,1,2,X'221f0801120f0a0d746f6b656e2d72656e616d65641801220808011201051a0103',NULL,NULL);
INSERT INTO write_event_mutations VALUES(78,0,4,2,1,X'2218080212080a06646f6f6d65641801220808011201021a0102',NULL,NULL);
INSERT INTO write_event_mutations VALUES(79,0,4,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(80,0,5,1,1,X'2a12080112070a056c6576656c180122036f6e65',NULL,NULL);
INSERT INTO write_event_mutations VALUES(81,0,5,1,2,X'2a12080112070a056c6576656c1801220374776f',NULL,NULL);
INSERT INTO write_event_mutations VALUES(82,0,5,1,2,X'2a1a0801120f0a0d6c6576656c2d72656e616d65641801220374776f',NULL,NULL);
INSERT INTO write_event_mutations VALUES(83,0,5,2,1,X'2a12080212070a057374616c65180122036f6e65',NULL,NULL);
INSERT INTO write_event_mutations VALUES(84,0,5,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(85,0,10,1,1,X'520c080110011a06666f6c646572',NULL,NULL);
INSERT INTO write_event_mutations VALUES(86,0,10,2,1,X'520e080210011a066e65737465642001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(87,0,10,2,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(88,0,1,1,2,X'0a3f08011203776562180222290a230a210a0f120d0a0b6578616d706c652f61707012080a04313030302a001a0276322001120208022a09080112050a030a0101',NULL,NULL);
INSERT INTO write_event_mutations VALUES(89,0,1,1,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(90,0,3,2,1,X'1a2c0802100422120a066e6f64652d6212010120fa83b7b4a3342a120a066e6f64652d6212080a060a040a000002',NULL,NULL);
INSERT INTO write_event_mutations VALUES(91,0,1,3,1,X'0a460803120a776f726b65722d617070180222290a230a210a0f120d0a0b6578616d706c652f61707012080a04313030302a001a0276312001120208022a09080112050a030a0102',NULL,NULL);
INSERT INTO write_event_mutations VALUES(92,0,2,4,1,X'120a08041002320408031001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(92,1,16,4,2,X'8201180804120c088587c0d806108081c0aa022206200528014804',NULL,NULL);
INSERT INTO write_event_mutations VALUES(93,0,16,4,2,X'8201180804120c088687c0d80610c085fdaa022206200528024805',NULL,NULL);
INSERT INTO write_event_mutations VALUES(94,0,17,2,2,X'8a01190802120c088587c0d80610f8f28aab02180120fb83b7b4a334',NULL,NULL);
INSERT INTO write_event_mutations VALUES(95,0,5,3,1,X'2a16080312070a056d6f7665641801220763617272696564',NULL,NULL);
INSERT INTO write_event_mutations VALUES(96,0,5,4,1,X'2a16080412070a056d6f7665641802220763617272696564',NULL,3);
INSERT INTO write_event_mutations VALUES(96,1,5,3,3,NULL,NULL,NULL);
INSERT INTO write_event_mutations VALUES(97,0,8,4,1,X'420c0804120862792d6167656e74',NULL,NULL);
INSERT INTO write_event_mutations VALUES(98,0,8,5,1,X'4208080512046c617374',NULL,NULL);
INSERT INTO write_event_mutations VALUES(99,0,19,3,1,X'9a011f08031208726f6f742d6f6e6520012880d4c4debd314204746573744a020102',NULL,NULL);
INSERT INTO write_event_mutations VALUES(100,0,19,4,1,X'9a0123080412086c696e6b2d6f6e65180120022880d4c4debd314204746573744a0201026001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(101,0,19,4,2,X'9a012a080412086c696e6b2d6f6e65180120022880d4c4debd314204746573744a02010250e0acc0ffbc316001',NULL,NULL);
INSERT INTO write_event_mutations VALUES(101,1,19,5,1,X'9a01260805120d757365722d72656465656d656418012880d4c4debd314204746573744a0201025804',NULL,NULL);
INSERT INTO write_event_mutations VALUES(102,0,19,3,2,X'9a012608031208726f6f742d6f6e6520012880d4c4debd3130c09fbaffbc314204746573744a020102',NULL,NULL);
CREATE TABLE format_version (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL
);
INSERT INTO format_version VALUES(1,4);
CREATE UNIQUE INDEX acme_issuance_attempts_one_open ON acme_issuance_attempts (hostname) WHERE open = 1;
CREATE INDEX acme_issuance_attempts_hostname ON acme_issuance_attempts (hostname, id);
CREATE INDEX idx_asset_versions_sha256 ON asset_versions (sha256);
CREATE INDEX idx_asset_versions_storage_key ON asset_versions (storage_key);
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
CREATE INDEX idx_scheduled_instances_deployment_ordinal
    ON scheduled_instances (deployment_id, instance_ordinal, id);
CREATE INDEX idx_agent_sessions_user ON agent_sessions (user_id, created_at);
CREATE INDEX idx_user_sessions_user ON user_sessions (user_id, created_at);
CREATE UNIQUE INDEX idx_value_keys_entity ON value_keys (kind, id);
CREATE INDEX idx_write_event_mutations_entity ON write_event_mutations (entity_type, entity_id, seq);
COMMIT;
