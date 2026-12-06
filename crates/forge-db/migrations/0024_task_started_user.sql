-- Compte du membre qui a lancé l'exécution (relais de son abonnement personnel). Vide : déclencheur ou clé d'API.
ALTER TABLE tasks ADD COLUMN started_user TEXT;
