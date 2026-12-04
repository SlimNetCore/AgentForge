-- Connexions propres à un agent (liste JSON d'identifiants de connexions définies dans les réglages).
-- Pas de ligne = l'agent utilise les connecteurs globaux.
CREATE TABLE agent_connections (
    agent_id    TEXT PRIMARY KEY NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    connections TEXT NOT NULL
);
