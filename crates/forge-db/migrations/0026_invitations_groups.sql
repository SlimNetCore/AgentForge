-- Invitations par lien, groupes de membres, restriction d'un pipeline à certains membres.
-- Le jeton d'invitation n'est jamais stocké : seule son empreinte l'est.
CREATE TABLE invitations (
    id         TEXT PRIMARY KEY NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    role       TEXT NOT NULL,
    created_by TEXT,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    used_at    TEXT,
    revoked_at TEXT
);

CREATE TABLE member_groups (
    id   TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL COLLATE NOCASE UNIQUE
);

CREATE TABLE group_members (
    group_id TEXT NOT NULL REFERENCES member_groups(id) ON DELETE CASCADE,
    user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, user_id)
);

-- Aucune ligne pour un pipeline : visible de tous. Au moins une : seulement les membres et groupes listés
-- (les administrateurs voient tout, décidé par la couche au-dessus).
CREATE TABLE pipeline_access (
    pipeline_id  TEXT NOT NULL,
    subject_type TEXT NOT NULL CHECK (subject_type IN ('user', 'group')),
    subject_id   TEXT NOT NULL,
    PRIMARY KEY (pipeline_id, subject_type, subject_id)
);
