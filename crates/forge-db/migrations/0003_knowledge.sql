-- Base de connaissance (RAG). Les vecteurs vivent dans une table virtuelle sqlite-vec
-- `vec_<kb_id>` par base (créée par forge-rag) dont le rowid = chunks.id.

ALTER TABLE knowledge_bases ADD COLUMN dimension INTEGER NOT NULL DEFAULT 0;

-- Empreinte des fichiers indexés : permet l'indexation incrémentale.
CREATE TABLE kb_files (
    kb_id TEXT NOT NULL REFERENCES knowledge_bases(id) ON DELETE CASCADE,
    path  TEXT NOT NULL,
    hash  TEXT NOT NULL,
    PRIMARY KEY (kb_id, path)
);

CREATE TABLE chunks (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    kb_id      TEXT NOT NULL REFERENCES knowledge_bases(id) ON DELETE CASCADE,
    path       TEXT NOT NULL,
    start_line INTEGER NOT NULL,
    end_line   INTEGER NOT NULL,
    content    TEXT NOT NULL
);
CREATE INDEX idx_chunks_kb_path ON chunks(kb_id, path);
