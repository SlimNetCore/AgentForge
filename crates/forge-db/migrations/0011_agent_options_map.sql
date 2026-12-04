-- Options de comportement par agent (JSON) : délégation, question à l'humain, confirmations, reprises, délai.
CREATE TABLE agent_options (
    agent_id TEXT PRIMARY KEY NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    options  TEXT NOT NULL
);

-- Nouveau type de lien « map » (pour chaque élément) : la contrainte CHECK est étendue en reconstruisant la table.
CREATE TABLE pipeline_edges_new (
    id             TEXT PRIMARY KEY NOT NULL,
    pipeline_id    TEXT NOT NULL REFERENCES pipelines(id) ON DELETE CASCADE,
    from_agent_id  TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    to_agent_id    TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    kind           TEXT NOT NULL CHECK (kind IN ('delegation', 'review', 'parallel', 'approval', 'map')),
    max_iterations INTEGER NOT NULL DEFAULT 5 CHECK (max_iterations > 0),
    condition      TEXT,
    UNIQUE (pipeline_id, from_agent_id, to_agent_id, kind)
);
INSERT INTO pipeline_edges_new (id, pipeline_id, from_agent_id, to_agent_id, kind, max_iterations, condition)
    SELECT id, pipeline_id, from_agent_id, to_agent_id, kind, max_iterations, condition FROM pipeline_edges;
DROP TABLE pipeline_edges;
ALTER TABLE pipeline_edges_new RENAME TO pipeline_edges;
CREATE INDEX idx_pipeline_edges_pipeline ON pipeline_edges(pipeline_id);
