-- Feature attachments: the files a Feature's description uses.
--
-- A Feature's description is Markdown like an issue's or a page's, and it can
-- embed `/api/attachments/N`. Issues, pages and comments record that use in
-- `attachment_links`, whose entity type is fixed by a CHECK. A Feature keeps
-- its own rows here instead, the way milestone check evidence keeps its file
-- in `milestone_check_results`. A row is what stops the orphan sweep from
-- deleting the file, and it is what lets the Feature's readers open it.
--
-- Rows are reconciled from the description on every attributed save. They go
-- with the Feature when it is deleted, and with the attachment when that is
-- deleted. Nothing is backfilled: no released version stored Features.

CREATE TABLE feature_attachments (
    feature_id    INTEGER NOT NULL REFERENCES features(id) ON DELETE CASCADE,
    attachment_id INTEGER NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
    created_at    TEXT    NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (feature_id, attachment_id)
) WITHOUT ROWID;

CREATE INDEX idx_feature_attachments_attachment ON feature_attachments(attachment_id);
