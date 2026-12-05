//! Stockage vectoriel : une table virtuelle `sqlite-vec` (`vec0`) par base de connaissance,
//! dont le rowid est l'id du chunk dans `chunks`. Les écritures se font par lots (une transaction
//! pour des centaines de fichiers) : c'est ce qui permet d'indexer de très grands corpus.

use std::collections::HashMap;

use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};

use crate::chunk::Chunk;
use crate::error::{RagError, RagResult};

/// Lignes par instruction `INSERT` multi-lignes (6 paramètres par ligne au plus : loin de la limite SQLite).
const ROWS_PER_INSERT: usize = 200;
/// Au-delà de ce nombre d'extraits, la recherche présélectionne par mots-clés avant de comparer les vecteurs.
pub const HYBRID_THRESHOLD: i64 = 50_000;
/// Nombre de candidats gardés par la présélection par mots-clés.
const HYBRID_CANDIDATES: i64 = 400;
/// Nombre d'occurrences de mots que la présélection accepte de parcourir pour une question.
const HYBRID_POSTINGS: i64 = 150_000;

#[derive(Debug, Clone)]
pub struct Hit {
    pub kb_id: String,
    pub path: String,
    pub start_line: i64,
    pub end_line: i64,
    pub content: String,
    /// Distance L2 entre vecteurs normalisés (plus petit = plus proche).
    pub distance: f64,
}

/// Ce que l'on sait d'un fichier déjà indexé.
#[derive(Debug, Clone)]
pub struct Known {
    pub hash: String,
    pub size: Option<i64>,
    pub mtime: Option<i64>,
}

/// Fichier prêt à être écrit : ses extraits et son empreinte.
pub struct FileWrite<'a> {
    pub path: &'a str,
    pub hash: &'a str,
    pub size: Option<i64>,
    pub mtime: Option<i64>,
    pub chunks: &'a [Chunk],
    /// Vrai si le fichier était déjà indexé : ses anciens extraits sont remplacés.
    pub existed: bool,
}

/// Nom de table dérivé de l'id. Validé strictement (hexadécimal et tirets) car il est interpolé dans
/// du SQL, d'où les `AssertSqlSafe` plus bas : aucune autre donnée externe n'y entre.
fn vec_table(kb_id: &str) -> RagResult<String> {
    if kb_id.is_empty() || !kb_id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(RagError::InvalidId(kb_id.to_owned()));
    }
    Ok(format!("vec_{}", kb_id.replace('-', "_")))
}

/// Normalisation L2 : la distance L2 devient équivalente à la distance cosinus.
fn encode(v: &[f32]) -> Vec<u8> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let scale = if norm > 0.0 { 1.0 / norm } else { 1.0 };
    v.iter().flat_map(|x| (x * scale).to_le_bytes()).collect()
}

pub async fn create_vec_table(pool: &SqlitePool, kb_id: &str, dim: usize) -> RagResult<()> {
    let table = vec_table(kb_id)?;
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE VIRTUAL TABLE IF NOT EXISTS {table} USING vec0(embedding float[{dim}])")))
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn drop_vec_table(pool: &SqlitePool, kb_id: &str) -> RagResult<()> {
    let table = vec_table(kb_id)?;
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}"))).execute(pool).await?;
    Ok(())
}

async fn delete_chunks(tx: &mut sqlx::Transaction<'_, Sqlite>, table: &str, kb_id: &str, path: &str) -> RagResult<()> {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM chunks WHERE kb_id = ? AND path = ?").bind(kb_id).bind(path).fetch_all(&mut **tx).await?;
    // Suppression vecteur par vecteur : un accès direct par rowid, jamais un parcours de la table vectorielle.
    for id in ids {
        sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE rowid = ?"))).bind(id).execute(&mut **tx).await?;
    }
    sqlx::query("DELETE FROM chunks WHERE kb_id = ? AND path = ?").bind(kb_id).bind(path).execute(&mut **tx).await?;
    Ok(())
}

/// Supprime les extraits (et vecteurs) des fichiers disparus ainsi que leur empreinte, en une transaction.
pub async fn remove_files(pool: &SqlitePool, kb_id: &str, paths: &[String]) -> RagResult<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let table = vec_table(kb_id)?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    for path in paths {
        delete_chunks(&mut tx, &table, kb_id, path).await?;
        sqlx::query("DELETE FROM kb_files WHERE kb_id = ? AND path = ?").bind(kb_id).bind(path).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Écrit un lot de fichiers en une seule transaction : anciens extraits retirés, nouveaux extraits,
/// vecteurs et empreintes insérés par instructions multi-lignes. `vectors` suit l'ordre des extraits
/// de `files`. Tout le lot est validé, ou rien.
pub async fn write_files(pool: &SqlitePool, kb_id: &str, files: &[FileWrite<'_>], vectors: &[Vec<f32>]) -> RagResult<()> {
    if files.is_empty() {
        return Ok(());
    }
    let table = vec_table(kb_id)?;
    let total: usize = files.iter().map(|f| f.chunks.len()).sum();
    if total != vectors.len() {
        return Err(RagError::Embedding(format!("{} vecteurs pour {total} extraits", vectors.len())));
    }
    // `IMMEDIATE` : le verrou d'écriture est pris d'emblée, donc les identifiants réservés ci-dessous
    // ne peuvent pas être pris par une autre indexation.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    for f in files.iter().filter(|f| f.existed) {
        delete_chunks(&mut tx, &table, kb_id, f.path).await?;
    }
    let last: i64 = sqlx::query_scalar(
        "SELECT MAX(COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'chunks'), 0), COALESCE((SELECT MAX(id) FROM chunks), 0))",
    )
    .fetch_one(&mut *tx)
    .await?;

    // (id, fichier, extrait) dans l'ordre des vecteurs.
    let rows: Vec<(i64, &str, &Chunk)> =
        files.iter().flat_map(|f| f.chunks.iter().map(move |c| (f.path, c))).zip(last + 1..).map(|((path, c), id)| (id, path, c)).collect();
    for batch in rows.chunks(ROWS_PER_INSERT) {
        let mut q: QueryBuilder<Sqlite> = QueryBuilder::new("INSERT INTO chunks (id, kb_id, path, start_line, end_line, content) ");
        q.push_values(batch, |mut b, (id, path, c)| {
            b.push_bind(*id)
                .push_bind(kb_id)
                .push_bind(*path)
                .push_bind(i64::try_from(c.start_line).unwrap_or(i64::MAX))
                .push_bind(i64::try_from(c.end_line).unwrap_or(i64::MAX))
                .push_bind(c.content.as_str());
        });
        q.build().execute(&mut *tx).await?;
    }
    let encoded: Vec<(i64, Vec<u8>)> = rows.iter().zip(vectors).map(|((id, _, _), v)| (*id, encode(v))).collect();
    for batch in encoded.chunks(ROWS_PER_INSERT) {
        let mut q: QueryBuilder<Sqlite> = QueryBuilder::new(format!("INSERT INTO {table}(rowid, embedding) "));
        q.push_values(batch, |mut b, (id, bytes)| {
            b.push_bind(*id).push_bind(bytes.as_slice());
        });
        q.build().execute(&mut *tx).await?;
    }
    for batch in files.chunks(ROWS_PER_INSERT) {
        let mut q: QueryBuilder<Sqlite> = QueryBuilder::new("INSERT INTO kb_files (kb_id, path, hash, size, mtime) ");
        q.push_values(batch, |mut b, f| {
            b.push_bind(kb_id).push_bind(f.path).push_bind(f.hash).push_bind(f.size).push_bind(f.mtime);
        });
        q.push(" ON CONFLICT(kb_id, path) DO UPDATE SET hash = excluded.hash, size = excluded.size, mtime = excluded.mtime");
        q.build().execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Met à jour la taille et la date de fichiers dont le contenu n'a pas changé (ils ne seront plus relus).
pub async fn touch_files(pool: &SqlitePool, kb_id: &str, files: &[(String, Option<i64>, Option<i64>)]) -> RagResult<()> {
    if files.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    for (path, size, mtime) in files {
        sqlx::query("UPDATE kb_files SET size = ?, mtime = ? WHERE kb_id = ? AND path = ?").bind(size).bind(mtime).bind(kb_id).bind(path).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Fichiers déjà indexés : chemin → empreinte, taille, date.
pub async fn known_files(pool: &SqlitePool, kb_id: &str) -> RagResult<HashMap<String, Known>> {
    let rows = sqlx::query("SELECT path, hash, size, mtime FROM kb_files WHERE kb_id = ?").bind(kb_id).fetch_all(pool).await?;
    rows.iter().map(|r| Ok((r.try_get("path")?, Known { hash: r.try_get("hash")?, size: r.try_get("size")?, mtime: r.try_get("mtime")? }))).collect()
}

/// Forme d'un mot dans l'index plein texte (`unicode61 remove_diacritics 2`) : minuscules, sans accents.
fn fold(word: &str) -> String {
    word.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            other => other,
        })
        .collect()
}

/// Mots de la question utilisables pour la présélection plein texte (trois lettres au moins, sans doublon).
fn query_words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 3).map(fold).collect();
    words.sort();
    words.dedup();
    words.truncate(24);
    words
}

/// Requête FTS : chaque mot entre guillemets (aucune syntaxe FTS ne peut s'y glisser), reliés par `OR`.
fn fts_query(words: &[String]) -> Option<String> {
    if words.is_empty() {
        return None;
    }
    Some(words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" OR "))
}

/// Garde les mots les plus rares de la question, dans la limite de `HYBRID_POSTINGS` occurrences à
/// parcourir : un mot présent dans presque tous les extraits coûte cher et ne départage rien.
async fn rarest_words(pool: &SqlitePool, words: Vec<String>) -> RagResult<Vec<String>> {
    let mut counted = Vec::with_capacity(words.len());
    for w in words {
        let docs: Option<i64> = sqlx::query_scalar("SELECT doc FROM chunks_fts_vocab WHERE term = ?").bind(&w).fetch_optional(pool).await?;
        // Mot absent de l'index : il ne ramènera rien, inutile de le chercher.
        if let Some(d) = docs.filter(|d| *d > 0) {
            counted.push((d, w));
        }
    }
    counted.sort();
    let mut budget = HYBRID_POSTINGS;
    let mut kept = Vec::new();
    for (docs, w) in counted {
        if !kept.is_empty() && docs > budget {
            break;
        }
        budget = budget.saturating_sub(docs);
        kept.push(w);
    }
    Ok(kept)
}

async fn is_large(pool: &SqlitePool, kb_id: &str) -> RagResult<bool> {
    // Lecture d'au plus `HYBRID_THRESHOLD` entrées d'index, au lieu d'un `COUNT(*)` sur toute la base.
    let row = sqlx::query("SELECT 1 FROM chunks WHERE kb_id = ? LIMIT 1 OFFSET ?").bind(kb_id).bind(HYBRID_THRESHOLD).fetch_optional(pool).await?;
    Ok(row.is_some())
}

async fn load_hits(pool: &SqlitePool, kb_id: &str, ranked: Vec<(i64, f64)>) -> RagResult<Vec<Hit>> {
    let mut hits = Vec::with_capacity(ranked.len());
    for (id, distance) in ranked {
        let row = sqlx::query("SELECT path, start_line, end_line, content FROM chunks WHERE id = ?").bind(id).fetch_optional(pool).await?;
        if let Some(r) = row {
            hits.push(Hit { kb_id: kb_id.to_owned(), path: r.try_get("path")?, start_line: r.try_get("start_line")?, end_line: r.try_get("end_line")?, content: r.try_get("content")?, distance });
        }
    }
    Ok(hits)
}

/// Comparaison exacte de la question à tous les vecteurs de la base.
async fn search_exact(pool: &SqlitePool, table: &str, query: &[u8], k: usize) -> RagResult<Vec<(i64, f64)>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT rowid, distance FROM {table} WHERE embedding MATCH ? AND k = ? ORDER BY distance")))
        .bind(query)
        .bind(i64::try_from(k).unwrap_or(i64::MAX))
        .fetch_all(pool)
        .await?;
    rows.iter().map(|m| Ok((m.try_get("rowid")?, m.try_get("distance")?))).collect()
}

/// Présélection par mots-clés (BM25), puis classement de ces seuls candidats par distance vectorielle.
async fn search_hybrid(pool: &SqlitePool, table: &str, kb_id: &str, query: &[u8], text: &str, k: usize) -> RagResult<Vec<(i64, f64)>> {
    let words = rarest_words(pool, query_words(text)).await?;
    let Some(fts) = fts_query(&words) else { return Ok(Vec::new()) };
    let candidates: Vec<i64> = sqlx::query_scalar(
        "SELECT f.rowid FROM chunks_fts f JOIN chunks c ON c.id = f.rowid \
         WHERE chunks_fts MATCH ? AND c.kb_id = ? ORDER BY f.rank LIMIT ?",
    )
    .bind(fts)
    .bind(kb_id)
    .bind(HYBRID_CANDIDATES)
    .fetch_all(pool)
    .await?;
    let mut ranked = Vec::with_capacity(candidates.len());
    for id in candidates {
        let d: Option<f64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT vec_distance_L2(embedding, ?) FROM {table} WHERE rowid = ?")))
            .bind(query)
            .bind(id)
            .fetch_optional(pool)
            .await?;
        if let Some(d) = d {
            ranked.push((id, d));
        }
    }
    ranked.sort_by(|a, b| a.1.total_cmp(&b.1));
    ranked.truncate(k);
    Ok(ranked)
}

/// Classement plein texte (BM25) des extraits d'une base contenant les mots de la question.
async fn search_lexical(pool: &SqlitePool, kb_id: &str, text: &str, n: usize) -> RagResult<Vec<i64>> {
    let words = rarest_words(pool, query_words(text)).await?;
    let Some(fts) = fts_query(&words) else { return Ok(Vec::new()) };
    ranked_ids(pool, kb_id, fts, n).await
}

/// Classement des extraits qui contiennent la question mot pour mot (citation exacte d'un passage).
async fn search_phrase(pool: &SqlitePool, kb_id: &str, text: &str, n: usize) -> RagResult<Vec<i64>> {
    let tokens: Vec<String> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(fold).take(24).collect();
    if tokens.len() < 3 {
        return Ok(Vec::new());
    }
    ranked_ids(pool, kb_id, format!("\"{}\"", tokens.join(" ")), n).await
}

/// Extraits d'ouverture des fichiers dont le nom (ou le chemin) répond à la question : quand on cherche un
/// document par son titre, celui-ci est souvent dans le nom du fichier plutôt que dans son texte.
async fn search_paths(pool: &SqlitePool, kb_id: &str, text: &str) -> RagResult<Vec<i64>> {
    let words = query_words(text);
    if words.len() < 2 {
        return Ok(Vec::new());
    }
    let rows = sqlx::query("SELECT path, MIN(id) AS first FROM chunks WHERE kb_id = ? GROUP BY path").bind(kb_id).fetch_all(pool).await?;
    let mut scored: Vec<(usize, i64)> = Vec::new();
    for r in rows {
        let path: String = r.try_get("path")?;
        let folded = fold(&path);
        let hit = words.iter().filter(|w| folded.contains(w.as_str())).count();
        // Au moins les deux tiers des mots de la question doivent figurer dans le nom.
        if hit >= 2 && hit * 3 >= words.len() * 2 {
            scored.push((hit, r.try_get("first")?));
        }
    }
    scored.sort_by(|a, b| b.cmp(a));
    Ok(scored.into_iter().take(3).map(|(_, id)| id).collect())
}

async fn ranked_ids(pool: &SqlitePool, kb_id: &str, fts: String, n: usize) -> RagResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT f.rowid FROM chunks_fts f JOIN chunks c ON c.id = f.rowid          WHERE chunks_fts MATCH ? AND c.kb_id = ? ORDER BY f.rank LIMIT ?",
    )
    .bind(fts)
    .bind(kb_id)
    .bind(i64::try_from(n).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await?)
}

/// Constante de la fusion par rangs réciproques (RRF).
const RRF_K: f64 = 60.0;

/// Les `k` extraits les plus pertinents pour la question : fusion (RRF) du classement vectoriel
/// (sens) et du classement plein texte (mots exacts, noms, citations). Les embeddings seuls
/// ratent les passages précis ; la voie lexicale les retrouve, et la phrase exacte pèse double.
/// Grande base : le classement vectoriel ne porte que sur les candidats présélectionnés par mots-clés.
/// Recherche hybride dans une base. `files` (chemins exacts) restreint les résultats à ces fichiers ; vide = toute la base.
pub async fn search(pool: &SqlitePool, kb_id: &str, query: &[f32], text: &str, k: usize, files: &[String]) -> RagResult<Vec<Hit>> {
    let table = vec_table(kb_id)?;
    let encoded = encode(query);
    // Avec un filtre, on élargit le lot de candidats : sinon les premiers de la base entière peuvent tous venir d'autres fichiers.
    let pool_size = if files.is_empty() { (k * 6).max(30) } else { 1000 };
    let allowed: Option<std::collections::HashSet<i64>> = if files.is_empty() {
        None
    } else {
        let mut ids = std::collections::HashSet::new();
        for f in files {
            ids.extend(sqlx::query_scalar::<_, i64>("SELECT id FROM chunks WHERE kb_id = ? AND path = ?").bind(kb_id).bind(f).fetch_all(pool).await?);
        }
        Some(ids)
    };
    let vector: Vec<i64> = if is_large(pool, kb_id).await? {
        let r = search_hybrid(pool, &table, kb_id, &encoded, text, pool_size).await?;
        if r.len() < k { search_exact(pool, &table, &encoded, pool_size).await? } else { r }
    } else {
        search_exact(pool, &table, &encoded, pool_size).await?
    }
    .into_iter()
    .map(|(id, _)| id)
    .collect();
    let lexical = search_lexical(pool, kb_id, text, pool_size).await.unwrap_or_default();
    let phrase = search_phrase(pool, kb_id, text, 5).await.unwrap_or_default();
    let by_path = search_paths(pool, kb_id, text).await.unwrap_or_default();
    let keep = |v: Vec<i64>| -> Vec<i64> { allowed.as_ref().map_or(v.clone(), |a| v.iter().copied().filter(|id| a.contains(id)).collect()) };
    let (vector, lexical, phrase, by_path) = (keep(vector), keep(lexical), keep(phrase), keep(by_path));

    let mut scores: HashMap<i64, f64> = HashMap::new();
    for (list, weight) in [(&vector, 1.0), (&lexical, 1.0), (&phrase, 2.0), (&by_path, 2.0)] {
        for (rank, id) in list.iter().enumerate() {
            *scores.entry(*id).or_default() += weight / (RRF_K + rank as f64 + 1.0);
        }
    }
    let mut fused: Vec<(i64, f64)> = scores.into_iter().collect();
    fused.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    fused.truncate(k);
    // Pseudo-distance (plus petit = meilleur) pour rester comparable entre bases : 0 = premier partout.
    let best = 4.0 / (RRF_K + 1.0);
    let ranked = fused.into_iter().map(|(id, score)| (id, (1.0 - score / best).max(0.0))).collect();
    load_hits(pool, kb_id, ranked).await
}

/// Fichiers distincts indexés dans une base.
pub async fn list_paths(pool: &SqlitePool, kb_id: &str) -> RagResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT DISTINCT path FROM chunks WHERE kb_id = ? ORDER BY path").bind(kb_id).fetch_all(pool).await?)
}

/// Copie les vecteurs d'une base depuis une base SQLite attachée sous le nom `schema` (export).
pub async fn copy_vectors_from_attached(tx: &mut sqlx::Transaction<'_, Sqlite>, kb_id: &str, schema: &str) -> RagResult<()> {
    let table = vec_table(kb_id)?;
    if !schema.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(RagError::InvalidId(schema.to_owned()));
    }
    sqlx::query(sqlx::AssertSqlSafe(format!("INSERT INTO main.{table}(rowid, embedding) SELECT rowid, embedding FROM {schema}.{table}"))).execute(&mut **tx).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{fts_query, query_words};

    #[test]
    fn query_words_are_folded_quoted_and_free_of_fts_syntax() {
        let words = query_words("Où est le contrat-cadre ? Sécurité NEAR(x)");
        assert_eq!(words, vec!["cadre", "contrat", "est", "near", "securite"]);
        assert_eq!(fts_query(&words), Some("\"cadre\" OR \"contrat\" OR \"est\" OR \"near\" OR \"securite\"".to_owned()));
        assert_eq!(fts_query(&query_words("a ? !")), None);
    }
}
