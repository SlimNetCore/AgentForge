-- Partage en lecture d'une conversation avec le reste de l'équipe.
ALTER TABLE assistant_sessions ADD COLUMN shared INTEGER NOT NULL DEFAULT 0;
