-- Une base de connaissance peut être attribuée à plusieurs agents, en plus de sa portée d'origine
-- (agent propriétaire ou équipe d'un pipeline).
CREATE TABLE kb_agents (
    kb_id    TEXT NOT NULL REFERENCES knowledge_bases(id) ON DELETE CASCADE,
    agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    PRIMARY KEY (kb_id, agent_id)
);
CREATE INDEX idx_kb_agents_agent ON kb_agents(agent_id);
