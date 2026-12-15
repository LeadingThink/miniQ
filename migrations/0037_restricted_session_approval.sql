ALTER TABLE session_approval_settings RENAME TO session_approval_settings_previous;
CREATE TABLE session_approval_settings (
  session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
  mode TEXT NOT NULL CHECK(mode IN ('alwaysAsk', 'auto', 'restrictedAuto', 'fullAccess'))
);
INSERT INTO session_approval_settings SELECT session_id, mode FROM session_approval_settings_previous;
DROP TABLE session_approval_settings_previous;