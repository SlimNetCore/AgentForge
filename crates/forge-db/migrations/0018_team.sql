-- Espace d'équipe : comptes, sessions, et de quoi refuser une écriture périmée.
CREATE TABLE users (
    id            TEXT PRIMARY KEY NOT NULL,
    email         TEXT NOT NULL COLLATE NOCASE UNIQUE,
    name          TEXT NOT NULL,
    role          TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    disabled      INTEGER NOT NULL DEFAULT 0,
    created_at    TEXT NOT NULL
);

-- Le jeton n'est jamais stocké en clair : seule son empreinte l'est.
CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY NOT NULL,
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
CREATE INDEX idx_sessions_user ON sessions(user_id);

-- Numéro de version : une modification partie d'une version dépassée est refusée.
ALTER TABLE agents ADD COLUMN version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE pipelines ADD COLUMN version INTEGER NOT NULL DEFAULT 1;

-- Qui a lancé l'exécution (nom affiché ; vide en mode local ou pour un déclencheur).
ALTER TABLE tasks ADD COLUMN started_by TEXT;
