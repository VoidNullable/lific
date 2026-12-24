-- Milestone checks: the acceptance side of a Milestone, kept apart from its
-- work. A check is a described test with a number that is never reused
-- inside its Milestone (PROJ-MS-n-Cm). Each outcome is a new row in
-- milestone_check_results with its verifier, time and optional evidence
-- (a note, a link, an attachment); the latest row is the check's result and
-- a check with none is pending. Results are never edited or removed, so a
-- failure stays readable after the check later passes.
--
-- A required check that is failed or pending keeps its Milestone from being
-- completed. Passing the last check never completes anything by itself.

ALTER TABLE milestones
    ADD COLUMN check_mark INTEGER NOT NULL DEFAULT 0
    CHECK(typeof(check_mark) = 'integer' AND check_mark >= 0);

CREATE TABLE milestone_checks (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    milestone_id INTEGER NOT NULL REFERENCES milestones(id) ON DELETE CASCADE,
    number       INTEGER NOT NULL,
    title        TEXT    NOT NULL,
    description  TEXT    NOT NULL DEFAULT '',
    required     INTEGER NOT NULL DEFAULT 1 CHECK(required IN (0, 1)),
    created_at   TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at   TEXT    NOT NULL DEFAULT (datetime('now')),
    UNIQUE(milestone_id, number)
);

CREATE TABLE milestone_check_results (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    check_id      INTEGER NOT NULL REFERENCES milestone_checks(id) ON DELETE CASCADE,
    result        TEXT    NOT NULL CHECK(result IN ('pending','passed','failed')),
    note          TEXT    NOT NULL DEFAULT '',
    url           TEXT    CHECK(url IS NULL OR url LIKE 'http://%' OR url LIKE 'https://%'),
    -- An explicitly deleted file leaves the rest of the result in place.
    attachment_id INTEGER REFERENCES attachments(id) ON DELETE SET NULL,
    verified_by   INTEGER,                          -- users.id; no FK, like audit_log
    verifier      TEXT,                             -- username at the time
    transport     TEXT    NOT NULL DEFAULT 'system',
    recorded_at   TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_milestone_check_results_check ON milestone_check_results(check_id, id);
CREATE INDEX idx_milestone_check_results_attachment ON milestone_check_results(attachment_id);

CREATE TRIGGER milestone_checks_updated AFTER UPDATE ON milestone_checks BEGIN
    UPDATE milestone_checks SET updated_at = datetime('now') WHERE id = NEW.id;
END;

-- Check numbers are never reused inside a Milestone.
CREATE TRIGGER milestone_checks_number AFTER INSERT ON milestone_checks BEGIN
    UPDATE milestones SET check_mark = MAX(check_mark, NEW.number) WHERE id = NEW.milestone_id;
END;

-- ── Invariants enforced at the write boundary ───────────────────────

CREATE TRIGGER milestone_check_results_fixed
BEFORE UPDATE OF check_id, result, note, url, verified_by, verifier, transport, recorded_at
ON milestone_check_results
BEGIN
    SELECT RAISE(ABORT, 'a recorded check result cannot be changed');
END;

CREATE TRIGGER milestone_check_results_kept BEFORE DELETE ON milestone_check_results
WHEN EXISTS (SELECT 1 FROM milestone_checks WHERE id = OLD.check_id)
BEGIN
    SELECT RAISE(ABORT, 'a recorded check result cannot be removed');
END;

CREATE TRIGGER milestone_check_results_open BEFORE INSERT ON milestone_check_results
WHEN (SELECT m.status FROM milestone_checks c JOIN milestones m ON m.id = c.milestone_id
       WHERE c.id = NEW.check_id) NOT IN ('planned', 'active')
BEGIN
    SELECT RAISE(ABORT, 'checks of a completed or cancelled milestone cannot change');
END;

CREATE TRIGGER milestone_checks_open BEFORE INSERT ON milestone_checks
WHEN (SELECT status FROM milestones WHERE id = NEW.milestone_id) NOT IN ('planned', 'active')
BEGIN
    SELECT RAISE(ABORT, 'checks of a completed or cancelled milestone cannot change');
END;

CREATE TRIGGER milestone_checks_kept BEFORE DELETE ON milestone_checks
WHEN EXISTS (SELECT 1 FROM milestones WHERE id = OLD.milestone_id)
 AND EXISTS (SELECT 1 FROM milestone_check_results WHERE check_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'a check with recorded results cannot be removed');
END;

CREATE TRIGGER milestone_checks_stay_required BEFORE UPDATE OF required ON milestone_checks
WHEN OLD.required = 1 AND NEW.required = 0
 AND EXISTS (SELECT 1 FROM milestone_check_results WHERE check_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'a required check with recorded results stays required');
END;

-- The completion gate: every required check's latest result is passed.
CREATE TRIGGER milestones_complete_needs_checks BEFORE UPDATE OF status ON milestones
WHEN NEW.status = 'completed' AND OLD.status IS NOT 'completed'
 AND EXISTS (
     SELECT 1 FROM milestone_checks c
     WHERE c.milestone_id = NEW.id AND c.required = 1
       AND COALESCE((SELECT r.result FROM milestone_check_results r
                      WHERE r.check_id = c.id ORDER BY r.id DESC LIMIT 1), 'pending') <> 'passed')
BEGIN
    SELECT RAISE(ABORT, 'a required check is failed or pending');
END;

-- ── Audit (on the Milestone: entity_type 'milestone') ───────────────

CREATE TRIGGER audit_milestone_checks_insert AFTER INSERT ON milestone_checks BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'attach', 'check', 'C' || NEW.number || ' ' || NEW.title
    FROM milestones m JOIN projects p ON p.id = m.project_id
    WHERE m.id = NEW.milestone_id;
END;

CREATE TRIGGER audit_milestone_checks_delete AFTER DELETE ON milestone_checks BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'detach', 'check', 'C' || OLD.number || ' ' || OLD.title
    FROM milestones m JOIN projects p ON p.id = m.project_id
    WHERE m.id = OLD.milestone_id;
END;

CREATE TRIGGER audit_milestone_checks_update AFTER UPDATE ON milestone_checks BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'update', 'check C' || NEW.number || ' title', OLD.title, NEW.title
    FROM milestones m JOIN projects p ON p.id = m.project_id
    WHERE m.id = NEW.milestone_id AND OLD.title IS NOT NEW.title;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'update', 'check C' || NEW.number || ' description',
           OLD.description, NEW.description
    FROM milestones m JOIN projects p ON p.id = m.project_id
    WHERE m.id = NEW.milestone_id AND OLD.description IS NOT NEW.description;

    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'update', 'check C' || NEW.number || ' required',
           CASE OLD.required WHEN 1 THEN 'required' ELSE 'optional' END,
           CASE NEW.required WHEN 1 THEN 'required' ELSE 'optional' END
    FROM milestones m JOIN projects p ON p.id = m.project_id
    WHERE m.id = NEW.milestone_id AND OLD.required IS NOT NEW.required;
END;

-- A recorded outcome: old_value is the result it replaces.
CREATE TRIGGER audit_milestone_check_results_insert AFTER INSERT ON milestone_check_results BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'milestone', m.id, p.identifier || '-MS-' || m.sequence,
           m.project_id, 'update', 'check C' || c.number,
           COALESCE((SELECT r.result FROM milestone_check_results r
                      WHERE r.check_id = NEW.check_id AND r.id < NEW.id
                      ORDER BY r.id DESC LIMIT 1), 'pending'),
           NEW.result
    FROM milestone_checks c
    JOIN milestones m ON m.id = c.milestone_id
    JOIN projects p ON p.id = m.project_id
    WHERE c.id = NEW.check_id;
END;
