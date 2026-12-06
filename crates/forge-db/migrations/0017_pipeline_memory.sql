-- Mémoire partagée d'un pipeline : notes communes à tous ses agents, relues à chaque exécution.
CREATE TABLE pipeline_memories (
    id          TEXT PRIMARY KEY NOT NULL,
    pipeline_id TEXT NOT NULL REFERENCES pipelines(id) ON DELETE CASCADE,
    content     TEXT NOT NULL,
    -- Nom de l'agent qui a écrit la note, ou « Vous » pour une note saisie à la main.
    author      TEXT NOT NULL,
    -- Exécution pendant laquelle la note a été écrite (vide pour une note saisie à la main).
    task_id     TEXT,
    created_at  TEXT NOT NULL
);
CREATE INDEX idx_pipeline_memories_pipeline ON pipeline_memories(pipeline_id, created_at);
