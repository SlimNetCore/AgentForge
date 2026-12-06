-- Résumé automatique de l'historique : texte, et numéro du dernier tour qu'il couvre.
ALTER TABLE assistant_sessions ADD COLUMN summary TEXT NOT NULL DEFAULT '';
ALTER TABLE assistant_sessions ADD COLUMN summary_upto INTEGER NOT NULL DEFAULT 0;
