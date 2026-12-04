-- Configuration non secrète (URLs d'instances, fournisseurs LLM, quotas…).
-- Les tokens et clés API restent dans le trousseau de l'OS, jamais ici.
CREATE TABLE settings (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
