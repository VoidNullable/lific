-- Every change to an issue, page or comment replaces its row in the search
-- index. The row was found with a plain comparison, which an FTS5 table has no
-- index for, so each save read the text of every document in the database.
-- `entity_type` and `entity_id` are indexed as text like the title and body
-- are, so MATCH finds the row, and the comparison decides that it is the one.
--
-- An index that has lost a row its table still holds must not leave the old
-- text behind. When MATCH finds nothing for a live record, the table is read
-- as it was before. A record in the trash has no row to find: moving it there
-- removed it, under these same rules.

DROP TRIGGER issues_ad;
CREATE TRIGGER issues_ad AFTER DELETE ON issues BEGIN
    DELETE FROM search_index WHERE rowid IN (
        SELECT rowid FROM search_index
         WHERE search_index MATCH 'entity_type : issue AND entity_id : "' || OLD.id || '"'
           AND entity_type = 'issue' AND entity_id = OLD.id
        UNION ALL
        SELECT s.rowid
          FROM (SELECT 1 WHERE OLD.deleted_at IS NULL AND NOT EXISTS (
                    SELECT 1 FROM search_index
                     WHERE search_index MATCH 'entity_type : issue AND entity_id : "' || OLD.id || '"'
                       AND entity_type = 'issue' AND entity_id = OLD.id))
         CROSS JOIN search_index s
         WHERE s.entity_type = 'issue' AND s.entity_id = OLD.id
    );
END;

DROP TRIGGER issues_au;
CREATE TRIGGER issues_au AFTER UPDATE ON issues
WHEN NEW.seq IS OLD.seq
BEGIN
    DELETE FROM search_index WHERE rowid IN (
        SELECT rowid FROM search_index
         WHERE search_index MATCH 'entity_type : issue AND entity_id : "' || OLD.id || '"'
           AND entity_type = 'issue' AND entity_id = OLD.id
        UNION ALL
        SELECT s.rowid
          FROM (SELECT 1 WHERE OLD.deleted_at IS NULL AND NOT EXISTS (
                    SELECT 1 FROM search_index
                     WHERE search_index MATCH 'entity_type : issue AND entity_id : "' || OLD.id || '"'
                       AND entity_type = 'issue' AND entity_id = OLD.id))
         CROSS JOIN search_index s
         WHERE s.entity_type = 'issue' AND s.entity_id = OLD.id
    );
    INSERT INTO search_index(title, body, entity_type, entity_id, project_id)
    SELECT NEW.title, NEW.description, 'issue', NEW.id, NEW.project_id
    WHERE NEW.deleted_at IS NULL;
END;

DROP TRIGGER pages_ad;
CREATE TRIGGER pages_ad AFTER DELETE ON pages BEGIN
    DELETE FROM search_index WHERE rowid IN (
        SELECT rowid FROM search_index
         WHERE search_index MATCH 'entity_type : page AND entity_id : "' || OLD.id || '"'
           AND entity_type = 'page' AND entity_id = OLD.id
        UNION ALL
        SELECT s.rowid
          FROM (SELECT 1 WHERE OLD.deleted_at IS NULL AND NOT EXISTS (
                    SELECT 1 FROM search_index
                     WHERE search_index MATCH 'entity_type : page AND entity_id : "' || OLD.id || '"'
                       AND entity_type = 'page' AND entity_id = OLD.id))
         CROSS JOIN search_index s
         WHERE s.entity_type = 'page' AND s.entity_id = OLD.id
    );
END;

DROP TRIGGER pages_au;
CREATE TRIGGER pages_au AFTER UPDATE ON pages
WHEN NEW.seq IS OLD.seq
BEGIN
    DELETE FROM search_index WHERE rowid IN (
        SELECT rowid FROM search_index
         WHERE search_index MATCH 'entity_type : page AND entity_id : "' || OLD.id || '"'
           AND entity_type = 'page' AND entity_id = OLD.id
        UNION ALL
        SELECT s.rowid
          FROM (SELECT 1 WHERE OLD.deleted_at IS NULL AND NOT EXISTS (
                    SELECT 1 FROM search_index
                     WHERE search_index MATCH 'entity_type : page AND entity_id : "' || OLD.id || '"'
                       AND entity_type = 'page' AND entity_id = OLD.id))
         CROSS JOIN search_index s
         WHERE s.entity_type = 'page' AND s.entity_id = OLD.id
    );
    INSERT INTO search_index(title, body, entity_type, entity_id, project_id)
    SELECT NEW.title, NEW.content, 'page', NEW.id, NEW.project_id
    WHERE NEW.deleted_at IS NULL;
END;

DROP TRIGGER comments_search_ad;
CREATE TRIGGER comments_search_ad AFTER DELETE ON comments BEGIN
    DELETE FROM search_index WHERE rowid IN (
        SELECT rowid FROM search_index
         WHERE search_index MATCH 'entity_type : comment AND entity_id : "' || OLD.id || '"'
           AND entity_type = 'comment' AND entity_id = OLD.id
        UNION ALL
        SELECT s.rowid
          FROM (SELECT 1 WHERE OLD.deleted_at IS NULL AND NOT EXISTS (
                    SELECT 1 FROM search_index
                     WHERE search_index MATCH 'entity_type : comment AND entity_id : "' || OLD.id || '"'
                       AND entity_type = 'comment' AND entity_id = OLD.id))
         CROSS JOIN search_index s
         WHERE s.entity_type = 'comment' AND s.entity_id = OLD.id
    );
END;

DROP TRIGGER comments_search_au;
CREATE TRIGGER comments_search_au AFTER UPDATE ON comments
WHEN NEW.seq IS OLD.seq
BEGIN
    DELETE FROM search_index WHERE rowid IN (
        SELECT rowid FROM search_index
         WHERE search_index MATCH 'entity_type : comment AND entity_id : "' || OLD.id || '"'
           AND entity_type = 'comment' AND entity_id = OLD.id
        UNION ALL
        SELECT s.rowid
          FROM (SELECT 1 WHERE OLD.deleted_at IS NULL AND NOT EXISTS (
                    SELECT 1 FROM search_index
                     WHERE search_index MATCH 'entity_type : comment AND entity_id : "' || OLD.id || '"'
                       AND entity_type = 'comment' AND entity_id = OLD.id))
         CROSS JOIN search_index s
         WHERE s.entity_type = 'comment' AND s.entity_id = OLD.id
    );
    INSERT INTO search_index(title, body, entity_type, entity_id, project_id)
    SELECT '', NEW.content, 'comment', NEW.id,
           COALESCE(
               (SELECT project_id FROM issues WHERE id = NEW.issue_id),
               (SELECT project_id FROM pages  WHERE id = NEW.page_id)
           )
    WHERE NEW.deleted_at IS NULL;
END;
