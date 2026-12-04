-- Outils autorisés par agent (liste JSON). Pas de ligne = tous les outils disponibles.
CREATE TABLE agent_tool_policies (
    agent_id TEXT PRIMARY KEY NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    tools    TEXT NOT NULL
);

-- Historique des versions d'un agent, d'un skill ou d'un pipeline (contenu JSON).
CREATE TABLE versions (
    id          TEXT PRIMARY KEY NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id   TEXT NOT NULL,
    label       TEXT NOT NULL DEFAULT '',
    content     TEXT NOT NULL,
    created_at  TEXT NOT NULL
);
CREATE INDEX idx_versions_entity ON versions(entity_type, entity_id, created_at);
