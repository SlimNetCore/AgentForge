-- Conversations du chat de connaissance : à leur propriétaire, partageables en lecture.
CREATE TABLE kb_conversations (
    id         TEXT PRIMARY KEY NOT NULL,
    owner      TEXT NOT NULL,
    agent_id   TEXT NOT NULL,
    title      TEXT NOT NULL DEFAULT '',
    shared     INTEGER NOT NULL DEFAULT 0,
    data       TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX kb_conversations_owner ON kb_conversations (owner, agent_id, updated_at DESC);
