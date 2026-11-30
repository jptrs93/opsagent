-- Materialised views of the write log for access control, maintained by the
-- reducer in pq/materialise.go; see backend/lib/authz for the rule model.
-- seq, event_time, and author are the envelope of the last write.
CREATE TABLE IF NOT EXISTS authz_grant_templates (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL,
    builtin      INTEGER NOT NULL,
    data_blob    BLOB    NOT NULL,  -- AuthzGrantTemplateSpec
    created_time INTEGER NOT NULL,  -- epoch ms
    seq          INTEGER NOT NULL,
    event_time   INTEGER NOT NULL,  -- epoch ms
    author       INTEGER NOT NULL
);

-- A grant applies a rule or a template to the users it selects. name is ''
-- for a grant without one, and template_id is 0 for a grant that carries its
-- own rule.
CREATE TABLE IF NOT EXISTS authz_grants (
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
