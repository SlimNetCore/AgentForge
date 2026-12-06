-- Conversations avec l'Assistant : une session par suite de tours, propre à son propriétaire.
-- Propriétaire vide : application locale (ou clé d'API du serveur).
CREATE TABLE assistant_sessions (
    id           TEXT PRIMARY KEY NOT NULL,
    owner        TEXT NOT NULL DEFAULT '',
    title        TEXT NOT NULL DEFAULT '',
    provider     TEXT NOT NULL,
    model        TEXT NOT NULL,
    running_task TEXT,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);
CREATE INDEX idx_assistant_sessions_owner ON assistant_sessions(owner, updated_at);

CREATE TABLE assistant_turns (
    id         TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES assistant_sessions(id) ON DELETE CASCADE,
    seq        INTEGER NOT NULL,
    role       TEXT NOT NULL,
    content    TEXT NOT NULL,
    task_id    TEXT,
    error      INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
-- Un numéro par tour dans une session, et une seule réponse par tâche (le serveur et une relecture qui répare
-- une tâche interrompue peuvent toutes deux tenter de l'enregistrer).
CREATE UNIQUE INDEX idx_assistant_turns_session ON assistant_turns(session_id, seq);
CREATE UNIQUE INDEX idx_assistant_turns_task ON assistant_turns(task_id) WHERE task_id IS NOT NULL;
