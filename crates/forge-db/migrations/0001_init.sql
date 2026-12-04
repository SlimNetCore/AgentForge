-- AgentForge : schéma initial.
-- Les identifiants sont des UUID v4 (TEXT) ; les dates sont en RFC 3339 (TEXT, UTC).
-- Les embeddings (sqlite-vec) seront ajoutés en phase 5 par une migration dédiée.

CREATE TABLE agents (
    id             TEXT PRIMARY KEY NOT NULL,
    name           TEXT NOT NULL,
    role           TEXT NOT NULL,
    system_prompt  TEXT NOT NULL DEFAULT '',
    provider       TEXT NOT NULL CHECK (provider IN ('openai', 'anthropic', 'ollama')),
    model          TEXT NOT NULL,
    temperature    REAL NOT NULL DEFAULT 0.2,
    max_iterations INTEGER NOT NULL DEFAULT 10 CHECK (max_iterations > 0),
    pos_x          REAL NOT NULL DEFAULT 0,
    pos_y          REAL NOT NULL DEFAULT 0,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);

CREATE TABLE pipelines (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    enabled     INTEGER NOT NULL DEFAULT 1,
    trigger     TEXT NOT NULL DEFAULT '{}',
    created_at  TEXT NOT NULL
);

CREATE TABLE pipeline_edges (
    id             TEXT PRIMARY KEY NOT NULL,
    pipeline_id    TEXT NOT NULL REFERENCES pipelines(id) ON DELETE CASCADE,
    from_agent_id  TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    to_agent_id    TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    kind           TEXT NOT NULL CHECK (kind IN ('delegation', 'review', 'parallel')),
    max_iterations INTEGER NOT NULL DEFAULT 5 CHECK (max_iterations > 0),
    UNIQUE (pipeline_id, from_agent_id, to_agent_id, kind)
);
CREATE INDEX idx_pipeline_edges_pipeline ON pipeline_edges(pipeline_id);

CREATE TABLE skills (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    content     TEXT NOT NULL,
    origin      TEXT NOT NULL CHECK (origin IN ('static', 'learned')),
    status      TEXT NOT NULL DEFAULT 'approved' CHECK (status IN ('pending', 'approved', 'rejected')),
    agent_id    TEXT REFERENCES agents(id) ON DELETE CASCADE,
    created_at  TEXT NOT NULL
);
CREATE INDEX idx_skills_agent ON skills(agent_id);

-- Association agent <-> skills partagés.
CREATE TABLE agent_skills (
    agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    skill_id TEXT NOT NULL REFERENCES skills(id) ON DELETE CASCADE,
    PRIMARY KEY (agent_id, skill_id)
);

CREATE TABLE knowledge_bases (
    id              TEXT PRIMARY KEY NOT NULL,
    name            TEXT NOT NULL,
    scope           TEXT NOT NULL CHECK (scope IN ('agent', 'team')),
    owner_id        TEXT,
    source          TEXT NOT NULL DEFAULT '{}',
    embedding_model TEXT NOT NULL,
    created_at      TEXT NOT NULL
);
CREATE INDEX idx_knowledge_owner ON knowledge_bases(scope, owner_id);

CREATE TABLE tasks (
    id           TEXT PRIMARY KEY NOT NULL,
    pipeline_id  TEXT REFERENCES pipelines(id) ON DELETE SET NULL,
    agent_id     TEXT REFERENCES agents(id) ON DELETE SET NULL,
    title        TEXT NOT NULL,
    external_ref TEXT,
    status       TEXT NOT NULL DEFAULT 'pending'
                 CHECK (status IN ('pending', 'running', 'succeeded', 'failed', 'cancelled')),
    input        TEXT NOT NULL DEFAULT '{}',
    output       TEXT,
    error        TEXT,
    created_at   TEXT NOT NULL,
    finished_at  TEXT
);
CREATE INDEX idx_tasks_status ON tasks(status);
CREATE INDEX idx_tasks_pipeline ON tasks(pipeline_id);

CREATE TABLE agent_messages (
    id            TEXT PRIMARY KEY NOT NULL,
    task_id       TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    from_agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    to_agent_id   TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    kind          TEXT NOT NULL
                  CHECK (kind IN ('spec', 'request', 'response', 'approval', 'rejection', 'system')),
    summary       TEXT NOT NULL DEFAULT '',
    content       TEXT NOT NULL,
    created_at    TEXT NOT NULL
);
CREATE INDEX idx_messages_task ON agent_messages(task_id, created_at);
