-- A row records that this user has chosen their shortcuts, even if they
-- remove the last pin or the last pinned project is deleted. Without a row
-- the dock follows the first four projects in the user's sidebar.
CREATE TABLE user_docks (
    user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE
);

CREATE TABLE user_dock_pins (
    user_id    INTEGER NOT NULL REFERENCES user_docks(user_id) ON DELETE CASCADE,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,
    PRIMARY KEY (user_id, project_id)
);

CREATE INDEX idx_user_dock_pins_project ON user_dock_pins(project_id);
