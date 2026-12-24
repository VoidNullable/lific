-- Home's open-work chart and heatmap need the status changes of the last 91
-- days. They were found by reading every history row of that time, some with
-- whole descriptions in them. This index has only the status changes, about
-- one row in seven, with every column Home reads.

CREATE INDEX idx_audit_status
    ON audit_log(ts, entity_type, entity_id, project_id, actor_user_id, new_value)
    WHERE field = 'status';
