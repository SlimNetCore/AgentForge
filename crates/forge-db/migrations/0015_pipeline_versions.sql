-- Numéro de version (v1, v2…) : stable même quand les plus anciennes sont purgées.
ALTER TABLE versions ADD COLUMN number INTEGER NOT NULL DEFAULT 0;
UPDATE versions SET number = (
    SELECT COUNT(*) FROM versions v2
    WHERE v2.entity_type = versions.entity_type AND v2.entity_id = versions.entity_id
      AND (v2.created_at < versions.created_at OR (v2.created_at = versions.created_at AND v2.rowid <= versions.rowid))
);

-- Version du pipeline utilisée par chaque exécution.
CREATE TABLE task_versions (
    task_id    TEXT PRIMARY KEY NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    version_id TEXT NOT NULL,
    number     INTEGER NOT NULL
);
CREATE INDEX idx_task_versions_version ON task_versions(version_id);
