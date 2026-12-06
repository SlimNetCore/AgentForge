-- Fil d'activité de l'espace d'équipe : auteur, action, objet. Jamais de contenu.
CREATE TABLE activity (
    seq          INTEGER PRIMARY KEY AUTOINCREMENT,
    id           TEXT NOT NULL UNIQUE,
    at           TEXT NOT NULL,
    actor_id     TEXT,
    actor_name   TEXT NOT NULL,
    kind         TEXT NOT NULL,
    subject_type TEXT NOT NULL,
    subject_id   TEXT,
    subject_name TEXT NOT NULL,
    pipeline_id  TEXT
);
