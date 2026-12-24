-- "What was said in this project since 14:00" had to read every comment in it.
-- This index has the live ones in the order they were written, so the answer
-- costs as much as there is to say.

CREATE INDEX idx_comments_created ON comments(created_at, id) WHERE deleted_at IS NULL;
