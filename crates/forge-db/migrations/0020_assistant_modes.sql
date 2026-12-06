-- Modes de permission des conversations (ask : demander avant chaque modification, auto : accepter, plan : lire
-- seulement), état « annulé » d'un tour, et journal de ce que chaque tour a créé ou modifié (pour l'annuler).
ALTER TABLE assistant_sessions ADD COLUMN mode TEXT NOT NULL DEFAULT 'auto';
ALTER TABLE assistant_turns ADD COLUMN undone INTEGER NOT NULL DEFAULT 0;

CREATE TABLE assistant_changes (
    task_id     TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id   TEXT NOT NULL,
    seq         INTEGER NOT NULL,
    action      TEXT NOT NULL,
    label       TEXT NOT NULL,
    before      TEXT,
    after       TEXT NOT NULL,
    PRIMARY KEY (task_id, entity_type, entity_id)
);
