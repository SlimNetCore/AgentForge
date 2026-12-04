-- Indexation de très grands corpus.

-- Taille et date de modification du fichier au moment de l'indexation : un fichier inchangé est
-- reconnu sans être relu (l'empreinte du contenu reste la référence quand l'une des deux diffère).
ALTER TABLE kb_files ADD COLUMN size INTEGER;
ALTER TABLE kb_files ADD COLUMN mtime INTEGER;

-- Index plein texte des extraits : sert de présélection (BM25) avant le classement vectoriel
-- quand une base est trop grande pour comparer la question à tous ses vecteurs.
CREATE VIRTUAL TABLE chunks_fts USING fts5(
    content,
    content = 'chunks',
    content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER chunks_fts_insert AFTER INSERT ON chunks BEGIN
    INSERT INTO chunks_fts(rowid, content) VALUES (new.id, new.content);
END;

CREATE TRIGGER chunks_fts_delete AFTER DELETE ON chunks BEGIN
    INSERT INTO chunks_fts(chunks_fts, rowid, content) VALUES ('delete', old.id, old.content);
END;

-- Fréquence de chaque mot dans l'index : la recherche ne présélectionne que sur les mots les plus rares
-- de la question, pour que son coût ne dépende pas des mots présents partout.
CREATE VIRTUAL TABLE chunks_fts_vocab USING fts5vocab(chunks_fts, 'row');

-- Extraits déjà indexés avant cette version.
INSERT INTO chunks_fts(chunks_fts) VALUES ('rebuild');
