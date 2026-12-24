-- Same representation as project and module icons: emoji, lucide:Name or NULL.
ALTER TABLE features ADD COLUMN emoji TEXT;

CREATE TRIGGER audit_feature_icon AFTER UPDATE OF emoji ON features
WHEN OLD.emoji IS NOT NEW.emoji BEGIN
    INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, entity_label,
                           project_id, action, field, old_value, new_value)
    SELECT (SELECT user_id FROM _actor_state WHERE id = 1),
           COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'),
           'feature', NEW.id,
           (SELECT identifier FROM projects WHERE id = NEW.project_id) || '-FEAT-' || NEW.sequence,
           NEW.project_id, 'update', 'emoji', OLD.emoji, NEW.emoji;
END;
