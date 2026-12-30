-- Internal storage scope for conversations without a user project.
INSERT OR IGNORE INTO workspaces (id, path, name, created_at, updated_at, additional_paths_json)
VALUES ('', '', '最近', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP, '[]');