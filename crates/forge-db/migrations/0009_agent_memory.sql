-- Mémoire persistante d'un agent : notes durables relues à chaque exécution.
CREATE TABLE agent_memories (
    id         TEXT PRIMARY KEY NOT NULL,
    agent_id   TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    content    TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_agent_memories_agent ON agent_memories(agent_id, created_at);
