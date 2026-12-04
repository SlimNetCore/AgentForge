-- Branche conditionnelle : le lien n'est suivi que si la sortie de l'agent amont remplit la condition
-- (« contains:texte » ou « not_contains:texte »). NULL = toujours.
ALTER TABLE pipeline_edges ADD COLUMN condition TEXT;
