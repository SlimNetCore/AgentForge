-- Reprise d'une exécution : sortie de chaque agent déjà terminé, pour ne pas le rejouer.
CREATE TABLE task_node_outputs (
    task_id    TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    agent_id   TEXT NOT NULL,
    output     TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (task_id, agent_id)
);

-- Nouveau type de lien « approval » (validation humaine) : SQLite ne sait pas modifier un CHECK,
-- la table est donc reconstruite à l'identique avec la contrainte étendue.
CREATE TABLE pipeline_edges_new (
    id             TEXT PRIMARY KEY NOT NULL,
    pipeline_id    TEXT NOT NULL REFERENCES pipelines(id) ON DELETE CASCADE,
    from_agent_id  TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    to_agent_id    TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    kind           TEXT NOT NULL CHECK (kind IN ('delegation', 'review', 'parallel', 'approval')),
    max_iterations INTEGER NOT NULL DEFAULT 5 CHECK (max_iterations > 0),
    UNIQUE (pipeline_id, from_agent_id, to_agent_id, kind)
);
INSERT INTO pipeline_edges_new (id, pipeline_id, from_agent_id, to_agent_id, kind, max_iterations)
    SELECT id, pipeline_id, from_agent_id, to_agent_id, kind, max_iterations FROM pipeline_edges;
DROP TABLE pipeline_edges;
ALTER TABLE pipeline_edges_new RENAME TO pipeline_edges;
CREATE INDEX idx_pipeline_edges_pipeline ON pipeline_edges(pipeline_id);
