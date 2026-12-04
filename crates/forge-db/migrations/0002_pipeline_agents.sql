-- Nœuds d'un pipeline (un pipeline peut contenir un agent seul, sans arête).
CREATE TABLE pipeline_agents (
    pipeline_id TEXT NOT NULL REFERENCES pipelines(id) ON DELETE CASCADE,
    agent_id    TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    PRIMARY KEY (pipeline_id, agent_id)
);

-- Déduplication des tickets déclencheurs (scheduler).
CREATE INDEX idx_tasks_pipeline_ref ON tasks(pipeline_id, external_ref);
