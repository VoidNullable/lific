-- A NULL project is the instance default. Project archives deliberately
-- carry neither a destination nor its signing key.
CREATE TABLE webhook_settings (
    project_id     INTEGER UNIQUE REFERENCES projects(id) ON DELETE CASCADE,
    mode           TEXT NOT NULL CHECK (mode IN ('off','inherit','custom')),
    url            TEXT,
    secret         TEXT,
    events         TEXT,
    after_audit_id INTEGER NOT NULL,
    CHECK ((url IS NULL) = (secret IS NULL)),
    CHECK (mode = 'custom' OR (url IS NULL AND events IS NULL))
);
CREATE UNIQUE INDEX webhook_instance ON webhook_settings((1)) WHERE project_id IS NULL;

-- The cursor is the last audit row *enqueued*, not the last successful
-- delivery. Network failures must never hold up audit pruning.
CREATE TABLE webhook_state (
    id       INTEGER PRIMARY KEY CHECK (id = 1),
    cursor   INTEGER NOT NULL,
    statement_start INTEGER NOT NULL,
    edit_start INTEGER
);
INSERT INTO webhook_state VALUES (1, 0, 0, NULL);

-- All rows for an edited entity point to its first audit id. A savepoint
-- around a logical edit sets edit_start before writing its first field.
-- Outside an edit, use the start of the SQL row update. In either case the
-- writer holds the SQLite lock until the audit records have been stamped.
ALTER TABLE audit_log ADD COLUMN mutation_id INTEGER;
CREATE INDEX webhook_mutation ON audit_log(mutation_id) WHERE mutation_id IS NOT NULL;
CREATE TRIGGER webhook_issue_update BEFORE UPDATE ON issues
WHEN (SELECT edit_start FROM webhook_state) IS NULL
 AND EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
BEGIN
    UPDATE webhook_state SET statement_start = (SELECT COALESCE(max(id),0) FROM audit_log);
END;
CREATE TRIGGER webhook_comment_update BEFORE UPDATE ON comments
WHEN (SELECT edit_start FROM webhook_state) IS NULL
 AND EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
BEGIN
    UPDATE webhook_state SET statement_start = (SELECT COALESCE(max(id),0) FROM audit_log);
END;
CREATE TRIGGER webhook_page_update BEFORE UPDATE ON pages
WHEN (SELECT edit_start FROM webhook_state) IS NULL
 AND EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
BEGIN
    UPDATE webhook_state SET statement_start = (SELECT COALESCE(max(id),0) FROM audit_log);
END;
CREATE TRIGGER webhook_plan_update BEFORE UPDATE ON plans
WHEN (SELECT edit_start FROM webhook_state) IS NULL
 AND EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
BEGIN
    UPDATE webhook_state SET statement_start = (SELECT COALESCE(max(id),0) FROM audit_log);
END;
CREATE TRIGGER webhook_step_update BEFORE UPDATE ON plan_steps
WHEN (SELECT edit_start FROM webhook_state) IS NULL
 AND EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
BEGIN
    UPDATE webhook_state SET statement_start = (SELECT COALESCE(max(id),0) FROM audit_log);
END;
CREATE TRIGGER webhook_audit_stamp AFTER INSERT ON audit_log
WHEN (NEW.action = 'update' OR (SELECT edit_start FROM webhook_state) IS NOT NULL)
 AND NEW.transport != 'imported'
 AND NEW.project_id IS NOT NULL
 AND NEW.entity_type IN ('issue','comment','page','plan','plan_step')
 AND EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
BEGIN
    -- The entity index lets a cascade interleave other entities' rows.
    UPDATE audit_log SET mutation_id = (
        SELECT min(id) FROM audit_log
        WHERE entity_type = NEW.entity_type AND entity_id = NEW.entity_id
          AND project_id = NEW.project_id AND transport != 'imported'
          AND id > (SELECT COALESCE(edit_start, statement_start) FROM webhook_state)
    )
    WHERE id = NEW.id;
END;
CREATE INDEX webhook_targets ON webhook_settings(project_id) WHERE url IS NOT NULL;

-- A pending event initially holds an audit reference. Once the receiver
-- has room, replace it with the exact bytes to sign on every attempt.
-- Project overrides that only change events share the instance receiver.
CREATE TABLE webhook_deliveries (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id   INTEGER REFERENCES projects(id) ON DELETE CASCADE,
    via_instance INTEGER NOT NULL,
    receiver     INTEGER GENERATED ALWAYS AS (CASE WHEN NOT via_instance THEN project_id END) VIRTUAL,
    event        TEXT NOT NULL,
    deferred_audit_id INTEGER,
    payload      TEXT,
    status       TEXT NOT NULL DEFAULT 'pending'
                 CHECK (status IN ('pending','delivered','failed','cancelled')),
    attempts     INTEGER NOT NULL DEFAULT 0,
    next_attempt INTEGER NOT NULL DEFAULT (unixepoch()),
    leased       INTEGER NOT NULL DEFAULT 0,
    http_status  INTEGER,
    error        TEXT,
    created_at   TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK ((status = 'pending') = (payload IS NOT NULL) + (deferred_audit_id IS NOT NULL))
);
CREATE INDEX webhook_due ON webhook_deliveries(next_attempt, id) WHERE status = 'pending' AND payload IS NOT NULL;
-- Grouping by receiver otherwise sorts entire bodies into a temporary table.
CREATE INDEX webhook_payloads ON webhook_deliveries(receiver, octet_length(payload))
    WHERE status = 'pending' AND payload IS NOT NULL;
CREATE INDEX webhook_leases ON webhook_deliveries(receiver, next_attempt) WHERE status = 'pending' AND leased = 1;
CREATE INDEX webhook_deferred ON webhook_deliveries(receiver, id) WHERE deferred_audit_id IS NOT NULL;
CREATE UNIQUE INDEX webhook_audit_ref ON webhook_deliveries(deferred_audit_id) WHERE deferred_audit_id IS NOT NULL;
CREATE INDEX webhook_tests ON webhook_deliveries(project_id, created_at) WHERE event = 'webhook.test';
CREATE INDEX webhook_log ON webhook_deliveries(project_id, id);
CREATE INDEX webhook_instance_log ON webhook_deliveries(id) WHERE via_instance = 1;
CREATE INDEX webhook_expiry ON webhook_deliveries(created_at) WHERE status != 'pending';
