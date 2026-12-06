-- Journal d'audit : actions des agents (appels d'outils), avec leur issue.
CREATE TABLE audit_log (
    id          TEXT PRIMARY KEY NOT NULL,
    created_at  TEXT NOT NULL,
    task_id     TEXT NOT NULL,
    pipeline_id TEXT,
    agent_id    TEXT NOT NULL,
    agent_name  TEXT NOT NULL,
    tool        TEXT NOT NULL,
    detail      TEXT NOT NULL,
    outcome     TEXT NOT NULL,
    redacted    INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_audit_pipeline ON audit_log(pipeline_id);
