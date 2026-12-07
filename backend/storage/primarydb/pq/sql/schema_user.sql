-- users is a materialised view of the write log, one row per live account,
-- maintained by the reducer in pq/materialise.go.

CREATE TABLE IF NOT EXISTS users (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL,   -- '' on a user of an earlier release that never chose one
    email         TEXT    NOT NULL DEFAULT '',
    password_hash TEXT    NOT NULL DEFAULT '',  -- Argon2id; '' while no password is set
    status        INTEGER NOT NULL,   -- UserStatus
    invite        INTEGER NOT NULL DEFAULT 0,   -- the invite the user followed; 0 when none
    data_blob     BLOB    NOT NULL,   -- UserAuthentication: WebAuthn id and credentials
    metadata      BLOB    NOT NULL  -- WriteMetadata of the last write
);

-- An invite and a recovery are materialised views of the write log, one row
-- for each, with the entity as data_blob.
CREATE TABLE IF NOT EXISTS user_invites (
    id        INTEGER PRIMARY KEY,
    data_blob BLOB    NOT NULL,   -- UserInvite
    metadata  BLOB    NOT NULL  -- WriteMetadata of the last write
);

CREATE TABLE IF NOT EXISTS user_recoveries (
    id        INTEGER PRIMARY KEY,
    user_id   INTEGER NOT NULL,
    data_blob BLOB    NOT NULL,   -- UserRecovery
    metadata  BLOB    NOT NULL  -- WriteMetadata of the last write
);

-- Agent and user sessions are materialised views of the write log too, one
-- row per session keyed by its stream entity id, with the id inside the
-- token as session_id. Sessions are never deleted.
CREATE TABLE IF NOT EXISTS agent_sessions (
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
    invite             INTEGER NOT NULL DEFAULT 0,  -- the agent session invite the request followed, 0 when none
    metadata           BLOB    NOT NULL  -- WriteMetadata of the last write
);

CREATE INDEX IF NOT EXISTS idx_agent_sessions_user ON agent_sessions (user_id, created_at);

-- An agent session invite is a materialised view of the write log, one row
-- for each, with the entity as data_blob.
CREATE TABLE IF NOT EXISTS agent_session_invites (
    id        INTEGER PRIMARY KEY,
    user_id   INTEGER NOT NULL,
    data_blob BLOB    NOT NULL,   -- AgentSessionInvite
    metadata  BLOB    NOT NULL  -- WriteMetadata of the last write
);

CREATE INDEX IF NOT EXISTS idx_agent_session_invites_user ON agent_session_invites (user_id);

CREATE TABLE IF NOT EXISTS user_sessions (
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

CREATE INDEX IF NOT EXISTS idx_user_sessions_user ON user_sessions (user_id, created_at);
