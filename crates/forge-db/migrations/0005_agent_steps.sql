-- Trace détaillée de l'exécution d'un agent (plan, appels d'outils, observations, réponse finale).
CREATE TABLE agent_steps (
    id         TEXT PRIMARY KEY NOT NULL,
    task_id    TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    agent_id   TEXT NOT NULL,
    seq        INTEGER NOT NULL,
    kind       TEXT NOT NULL,
    name       TEXT,
    content    TEXT NOT NULL,
    is_error   INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_steps_task ON agent_steps(task_id, created_at, seq);
