-- Milestones: optional, agreed delivery goals. Nothing here is required: an
-- Issue, a Plan or a Feature never needs a Milestone, and no project gets one
-- seeded.
--
-- Scope is explicit. Each row of milestone_issues is one path by which an
-- Issue entered the Milestone: picked directly, chosen from a Plan's steps or
-- chosen from a Feature's Issues. An Issue reached by several paths is still
-- one item. A Plan or Feature link never stands for work that was not chosen,
-- so a step added to the Plan later, or a new Issue linked to the Feature,
-- leaves the commitment alone.
--
-- Activation is explicit and happens once: it writes the starting scope to
-- milestone_baseline and stamps activated_at. Triggers refuse any later
-- change to either, and to the figures preserved when the Milestone closes.

CREATE TABLE milestones (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id    INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    sequence      INTEGER NOT NULL,                 -- identifier PROJ-MS-n
    title         TEXT    NOT NULL,
    goal          TEXT    NOT NULL DEFAULT '',
    status        TEXT    NOT NULL DEFAULT 'planned'
                          CHECK(status IN ('planned','active','completed','cancelled')),
    start_date    TEXT    CHECK(start_date IS NULL OR date(start_date) IS start_date),
    target_date   TEXT    CHECK(target_date IS NULL OR date(target_date) IS target_date),
    activated_at  TEXT,                             -- when the baseline was taken
    activated_by  INTEGER,                          -- users.id; no FK, like audit_log
    closed_at     TEXT,                             -- completion or cancellation time
    closed_by     INTEGER,
    final_figures TEXT,                             -- JSON figures preserved at close
    created_at    TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at    TEXT    NOT NULL DEFAULT (datetime('now')),
    UNIQUE(project_id, sequence),
    CHECK(status <> 'planned' OR activated_at IS NULL),
    CHECK(status NOT IN ('active','completed') OR activated_at IS NOT NULL),
    CHECK((status IN ('completed','cancelled')) = (closed_at IS NOT NULL)),
    CHECK((closed_at IS NULL) = (final_figures IS NULL))
);

CREATE INDEX idx_milestones_project ON milestones(project_id, status);

CREATE TABLE milestone_plans (
    milestone_id INTEGER NOT NULL REFERENCES milestones(id) ON DELETE CASCADE,
    plan_id      INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    created_at   TEXT    NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (milestone_id, plan_id)
) WITHOUT ROWID;

CREATE INDEX idx_milestone_plans_plan ON milestone_plans(plan_id);

CREATE TABLE milestone_features (
    milestone_id INTEGER NOT NULL REFERENCES milestones(id) ON DELETE CASCADE,
    feature_id   INTEGER NOT NULL REFERENCES features(id) ON DELETE CASCADE,
    created_at   TEXT    NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (milestone_id, feature_id)
) WITHOUT ROWID;

CREATE INDEX idx_milestone_features_feature ON milestone_features(feature_id);

-- source 'direct' has source_id = the Issue; 'plan' and 'feature' name the
-- record the Issue was chosen from. source_label keeps that record's
-- identifier, so the path still reads after the Plan or Feature is deleted:
-- deleting either never shrinks a commitment.
CREATE TABLE milestone_issues (
    milestone_id INTEGER NOT NULL REFERENCES milestones(id) ON DELETE CASCADE,
    issue_id     INTEGER NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    source       TEXT    NOT NULL CHECK(source IN ('direct','plan','feature')),
    source_id    INTEGER NOT NULL,
    source_label TEXT    NOT NULL,
    created_at   TEXT    NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (milestone_id, issue_id, source, source_id)
) WITHOUT ROWID;

CREATE INDEX idx_milestone_issues_issue ON milestone_issues(issue_id);

-- The starting scope. issue_id has no FK on purpose: the baseline keeps an
-- Issue that is later purged or moved, with its identifier and title as they
-- were at activation.
CREATE TABLE milestone_baseline (
    milestone_id INTEGER NOT NULL REFERENCES milestones(id) ON DELETE CASCADE,
    issue_id     INTEGER NOT NULL,
    identifier   TEXT    NOT NULL,
    title        TEXT    NOT NULL,
    status       TEXT    NOT NULL,                  -- the Issue's status at activation
    PRIMARY KEY (milestone_id, issue_id)
) WITHOUT ROWID;

CREATE TRIGGER milestones_updated AFTER UPDATE ON milestones BEGIN
    UPDATE milestones SET updated_at = datetime('now') WHERE id = NEW.id;
END;

-- ── Invariants enforced at the write boundary ───────────────────────

CREATE TRIGGER milestones_status_flow BEFORE UPDATE OF status ON milestones
WHEN NEW.status IS NOT OLD.status AND NOT (
    (OLD.status = 'planned' AND NEW.status IN ('active', 'cancelled'))
    OR (OLD.status = 'active' AND NEW.status IN ('completed', 'cancelled'))
)
BEGIN
    SELECT RAISE(ABORT, 'milestone status can only go planned to active or cancelled, and active to completed or cancelled');
END;

CREATE TRIGGER milestones_activation_fixed BEFORE UPDATE OF activated_at, activated_by ON milestones
WHEN OLD.activated_at IS NOT NULL
 AND (NEW.activated_at IS NOT OLD.activated_at OR NEW.activated_by IS NOT OLD.activated_by)
BEGIN
    SELECT RAISE(ABORT, 'a milestone baseline cannot be replaced');
END;

CREATE TRIGGER milestones_final_fixed BEFORE UPDATE OF closed_at, closed_by, final_figures ON milestones
WHEN OLD.closed_at IS NOT NULL
 AND (NEW.closed_at IS NOT OLD.closed_at OR NEW.closed_by IS NOT OLD.closed_by
      OR NEW.final_figures IS NOT OLD.final_figures)
BEGIN
    SELECT RAISE(ABORT, 'final milestone figures cannot be changed');
END;

-- Baseline rows are written only while the Milestone is still planned, which
-- is inside its activation. They are never edited, and only leave with the
-- Milestone itself (the cascade runs after the Milestone row is gone).
CREATE TRIGGER milestone_baseline_written_once BEFORE INSERT ON milestone_baseline
WHEN (SELECT activated_at FROM milestones WHERE id = NEW.milestone_id) IS NOT NULL
  OR (SELECT status FROM milestones WHERE id = NEW.milestone_id) IS NOT 'planned'
BEGIN
    SELECT RAISE(ABORT, 'a milestone baseline cannot be replaced');
END;

CREATE TRIGGER milestone_baseline_no_update BEFORE UPDATE ON milestone_baseline
BEGIN
    SELECT RAISE(ABORT, 'a milestone baseline cannot be replaced');
END;

CREATE TRIGGER milestone_baseline_no_delete BEFORE DELETE ON milestone_baseline
WHEN EXISTS (SELECT 1 FROM milestones WHERE id = OLD.milestone_id)
BEGIN
    SELECT RAISE(ABORT, 'a milestone baseline cannot be replaced');
END;

-- Milestone numbers are never reused, like issue, page, plan and feature
-- numbers.
ALTER TABLE project_number_sequences
    ADD COLUMN milestones INTEGER NOT NULL DEFAULT 0
    CHECK(typeof(milestones) = 'integer' AND milestones >= 0);

CREATE TRIGGER number_milestones_insert AFTER INSERT ON milestones BEGIN
    INSERT INTO project_number_sequences (project_id, milestones) VALUES (NEW.project_id, NEW.sequence)
    ON CONFLICT(project_id) DO UPDATE SET milestones = MAX(milestones, excluded.milestones);
END;
CREATE TRIGGER number_milestones_update AFTER UPDATE OF project_id, sequence ON milestones BEGIN
    INSERT INTO project_number_sequences (project_id, milestones) VALUES (NEW.project_id, NEW.sequence)
    ON CONFLICT(project_id) DO UPDATE SET milestones = MAX(milestones, excluded.milestones);
END;

-- ── Audit (entity_type 'milestone', entity_label PROJ-MS-n) ─────────

CREATE TRIGGER audit_milestones_insert AFTER INSERT ON milestones BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, new_value)
    VALUES (
        (SELECT user_id FROM _actor_state WHERE id = 1),
        COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
        'milestone', NEW.id,
        (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-MS-' || NEW.sequence,
        NEW.project_id, 'create', NEW.title
    );
END;

CREATE TRIGGER audit_milestones_delete AFTER DELETE ON milestones BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, old_value)
    VALUES (
        (SELECT user_id FROM _actor_state WHERE id = 1),
        COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
        'milestone', OLD.id,
        (SELECT identifier FROM projects WHERE id = OLD.project_id) || '-MS-' || OLD.sequence,
        OLD.project_id, 'delete', OLD.title
    );
END;

CREATE TRIGGER audit_milestones_update AFTER UPDATE ON milestones BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-MS-' || NEW.sequence,
           NEW.project_id, 'update', 'title', OLD.title, NEW.title
    WHERE OLD.title IS NOT NEW.title;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-MS-' || NEW.sequence,
           NEW.project_id, 'update', 'goal', OLD.goal, NEW.goal
    WHERE OLD.goal IS NOT NEW.goal;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-MS-' || NEW.sequence,
           NEW.project_id, 'update', 'status', OLD.status, NEW.status
    WHERE OLD.status IS NOT NEW.status;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-MS-' || NEW.sequence,
           NEW.project_id, 'update', 'start_date', OLD.start_date, NEW.start_date
    WHERE OLD.start_date IS NOT NEW.start_date;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-MS-' || NEW.sequence,
           NEW.project_id, 'update', 'target_date', OLD.target_date, NEW.target_date
    WHERE OLD.target_date IS NOT NEW.target_date;
END;

-- An Issue entering or leaving scope is recorded once, however many paths
-- lead to it: attach when its first path is added, detach when its last
-- path goes. issue_id is set so the Issue's own history shows it. The joins
-- skip the row when the Milestone or the Issue is already gone.

CREATE TRIGGER audit_milestone_issues_attach AFTER INSERT ON milestone_issues
WHEN (SELECT COUNT(*) FROM milestone_issues
       WHERE milestone_id = NEW.milestone_id AND issue_id = NEW.issue_id) = 1
BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, issue_id, action, field, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, NEW.issue_id, 'attach', 'issue',
           ip.identifier || '-' || i.sequence
    FROM milestones m
    JOIN projects p ON p.id = m.project_id
    JOIN issues i ON i.id = NEW.issue_id
    JOIN projects ip ON ip.id = i.project_id
    WHERE m.id = NEW.milestone_id;
    UPDATE milestones SET updated_at = datetime('now') WHERE id = NEW.milestone_id;
END;

CREATE TRIGGER audit_milestone_issues_detach AFTER DELETE ON milestone_issues
WHEN NOT EXISTS (SELECT 1 FROM milestone_issues
                  WHERE milestone_id = OLD.milestone_id AND issue_id = OLD.issue_id)
BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, issue_id, action, field, old_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, OLD.issue_id, 'detach', 'issue',
           ip.identifier || '-' || i.sequence
    FROM milestones m
    JOIN projects p ON p.id = m.project_id
    JOIN issues i ON i.id = OLD.issue_id
    JOIN projects ip ON ip.id = i.project_id
    WHERE m.id = OLD.milestone_id;
    UPDATE milestones SET updated_at = datetime('now') WHERE id = OLD.milestone_id;
END;

CREATE TRIGGER audit_milestone_plans_attach AFTER INSERT ON milestone_plans BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'attach', 'plan',
           pp.identifier || '-PLAN-' || pl.sequence
    FROM milestones m
    JOIN projects p ON p.id = m.project_id
    JOIN plans pl ON pl.id = NEW.plan_id
    JOIN projects pp ON pp.id = pl.project_id
    WHERE m.id = NEW.milestone_id;
    UPDATE milestones SET updated_at = datetime('now') WHERE id = NEW.milestone_id;
END;

CREATE TRIGGER audit_milestone_plans_detach AFTER DELETE ON milestone_plans BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'detach', 'plan',
           pp.identifier || '-PLAN-' || pl.sequence
    FROM milestones m
    JOIN projects p ON p.id = m.project_id
    JOIN plans pl ON pl.id = OLD.plan_id
    JOIN projects pp ON pp.id = pl.project_id
    WHERE m.id = OLD.milestone_id;
    UPDATE milestones SET updated_at = datetime('now') WHERE id = OLD.milestone_id;
END;

CREATE TRIGGER audit_milestone_features_attach AFTER INSERT ON milestone_features BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'attach', 'feature',
           fp.identifier || '-FEAT-' || f.sequence
    FROM milestones m
    JOIN projects p ON p.id = m.project_id
    JOIN features f ON f.id = NEW.feature_id
    JOIN projects fp ON fp.id = f.project_id
    WHERE m.id = NEW.milestone_id;
    UPDATE milestones SET updated_at = datetime('now') WHERE id = NEW.milestone_id;
END;

CREATE TRIGGER audit_milestone_features_detach AFTER DELETE ON milestone_features BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'detach', 'feature',
           fp.identifier || '-FEAT-' || f.sequence
    FROM milestones m
    JOIN projects p ON p.id = m.project_id
    JOIN features f ON f.id = OLD.feature_id
    JOIN projects fp ON fp.id = f.project_id
    WHERE m.id = OLD.milestone_id;
    UPDATE milestones SET updated_at = datetime('now') WHERE id = OLD.milestone_id;
END;
