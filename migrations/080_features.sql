-- Features: optional, durable descriptions of what a capability does today,
-- with the Issues and Plans that changed it. Nothing here is required: an
-- Issue or a Plan never needs a Feature, and no project gets one seeded.
--
-- A Feature belongs to one project and may name a home Module. It links
-- Issues and Plans of its own project explicitly, one row per link. A Plan
-- link never stands for the Plan's step Issues, and an Issue link never
-- moves the Issue out of its Module. Finishing, archiving or deleting a Plan
-- leaves the Feature in place; deleting a Plan or purging an Issue only
-- removes that link.

CREATE TABLE features (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    sequence    INTEGER NOT NULL,                                  -- identifier PROJ-FEAT-n
    module_id   INTEGER REFERENCES modules(id) ON DELETE SET NULL, -- home Module, optional
    title       TEXT    NOT NULL,
    description TEXT    NOT NULL DEFAULT '',
    status      TEXT    NOT NULL DEFAULT 'active'
                        CHECK(status IN ('active','archived')),
    created_at  TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at  TEXT    NOT NULL DEFAULT (datetime('now')),
    UNIQUE(project_id, sequence)
);

CREATE INDEX idx_features_module ON features(module_id);

CREATE TABLE feature_issues (
    feature_id INTEGER NOT NULL REFERENCES features(id) ON DELETE CASCADE,
    issue_id   INTEGER NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    created_at TEXT    NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (feature_id, issue_id)
) WITHOUT ROWID;

CREATE INDEX idx_feature_issues_issue ON feature_issues(issue_id);

CREATE TABLE feature_plans (
    feature_id INTEGER NOT NULL REFERENCES features(id) ON DELETE CASCADE,
    plan_id    INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    created_at TEXT    NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (feature_id, plan_id)
) WITHOUT ROWID;

CREATE INDEX idx_feature_plans_plan ON feature_plans(plan_id);

CREATE TRIGGER features_updated AFTER UPDATE ON features BEGIN
    UPDATE features SET updated_at = datetime('now') WHERE id = NEW.id;
END;

-- Feature numbers are never reused, like issue, page and plan numbers.
ALTER TABLE project_number_sequences
    ADD COLUMN features INTEGER NOT NULL DEFAULT 0
    CHECK(typeof(features) = 'integer' AND features >= 0);

CREATE TRIGGER number_features_insert AFTER INSERT ON features BEGIN
    INSERT INTO project_number_sequences (project_id, features) VALUES (NEW.project_id, NEW.sequence)
    ON CONFLICT(project_id) DO UPDATE SET features = MAX(features, excluded.features);
END;
CREATE TRIGGER number_features_update AFTER UPDATE OF project_id, sequence ON features BEGIN
    INSERT INTO project_number_sequences (project_id, features) VALUES (NEW.project_id, NEW.sequence)
    ON CONFLICT(project_id) DO UPDATE SET features = MAX(features, excluded.features);
END;

-- ── Audit (entity_type 'feature', entity_label PROJ-FEAT-n) ─────────

CREATE TRIGGER audit_features_insert AFTER INSERT ON features BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, new_value)
    VALUES (
        (SELECT user_id FROM _actor_state WHERE id = 1),
        COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
        'feature', NEW.id,
        (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-FEAT-' || NEW.sequence,
        NEW.project_id, 'create', NEW.title
    );
END;

CREATE TRIGGER audit_features_delete AFTER DELETE ON features BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, old_value)
    VALUES (
        (SELECT user_id FROM _actor_state WHERE id = 1),
        COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
        'feature', OLD.id,
        (SELECT identifier FROM projects WHERE id = OLD.project_id) || '-FEAT-' || OLD.sequence,
        OLD.project_id, 'delete', OLD.title
    );
END;

CREATE TRIGGER audit_features_update AFTER UPDATE ON features BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-FEAT-' || NEW.sequence,
           NEW.project_id, 'update', 'title', OLD.title, NEW.title
    WHERE OLD.title IS NOT NEW.title;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-FEAT-' || NEW.sequence,
           NEW.project_id, 'update', 'description', OLD.description, NEW.description
    WHERE OLD.description IS NOT NEW.description;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-FEAT-' || NEW.sequence,
           NEW.project_id, 'update', 'status', OLD.status, NEW.status
    WHERE OLD.status IS NOT NEW.status;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-FEAT-' || NEW.sequence,
           NEW.project_id, 'update', 'module',
           (SELECT name FROM modules WHERE id = OLD.module_id),
           (SELECT name FROM modules WHERE id = NEW.module_id)
    WHERE OLD.module_id IS NOT NEW.module_id;
END;

-- A link is recorded against the Feature: field names the linked record's
-- kind, the value its identifier. Issue links also carry issue_id so the
-- Issue's own history shows them. The joins skip the row when the Feature or
-- the linked record is already gone (a cascade from deleting either), which
-- the parent's own delete row already covers.

CREATE TRIGGER audit_feature_issues_attach AFTER INSERT ON feature_issues BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, issue_id, action, field, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', f.id, p.identifier || '-FEAT-' || f.sequence,
           f.project_id, NEW.issue_id, 'attach', 'issue',
           ip.identifier || '-' || i.sequence
    FROM features f
    JOIN projects p ON p.id = f.project_id
    JOIN issues i ON i.id = NEW.issue_id
    JOIN projects ip ON ip.id = i.project_id
    WHERE f.id = NEW.feature_id;
    UPDATE features SET updated_at = datetime('now') WHERE id = NEW.feature_id;
END;

CREATE TRIGGER audit_feature_issues_detach AFTER DELETE ON feature_issues BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, issue_id, action, field, old_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', f.id, p.identifier || '-FEAT-' || f.sequence,
           f.project_id, OLD.issue_id, 'detach', 'issue',
           ip.identifier || '-' || i.sequence
    FROM features f
    JOIN projects p ON p.id = f.project_id
    JOIN issues i ON i.id = OLD.issue_id
    JOIN projects ip ON ip.id = i.project_id
    WHERE f.id = OLD.feature_id;
    UPDATE features SET updated_at = datetime('now') WHERE id = OLD.feature_id;
END;

CREATE TRIGGER audit_feature_plans_attach AFTER INSERT ON feature_plans BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', f.id, p.identifier || '-FEAT-' || f.sequence,
           f.project_id, 'attach', 'plan',
           pp.identifier || '-PLAN-' || pl.sequence
    FROM features f
    JOIN projects p ON p.id = f.project_id
    JOIN plans pl ON pl.id = NEW.plan_id
    JOIN projects pp ON pp.id = pl.project_id
    WHERE f.id = NEW.feature_id;
    UPDATE features SET updated_at = datetime('now') WHERE id = NEW.feature_id;
END;

CREATE TRIGGER audit_feature_plans_detach AFTER DELETE ON feature_plans BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', f.id, p.identifier || '-FEAT-' || f.sequence,
           f.project_id, 'detach', 'plan',
           pp.identifier || '-PLAN-' || pl.sequence
    FROM features f
    JOIN projects p ON p.id = f.project_id
    JOIN plans pl ON pl.id = OLD.plan_id
    JOIN projects pp ON pp.id = pl.project_id
    WHERE f.id = OLD.feature_id;
    UPDATE features SET updated_at = datetime('now') WHERE id = OLD.feature_id;
END;
