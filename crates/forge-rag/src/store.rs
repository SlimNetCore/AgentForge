//! Stockage vectoriel : une table virtuelle `sqlite-vec` (`vec0`) par base de connaissance,
//! dont le rowid est l'id du chunk dans `chunks`.

use sqlx::{Row, SqlitePool};

use crate::chunk::Chunk;
use crate::error::{RagError, RagResult};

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

/// Supprime les chunks (et vecteurs) d'un fichier ainsi que son empreinte.
pub async fn remove_file(pool: &SqlitePool, kb_id: &str, path: &str) -> RagResult<()> {
    let table = vec_table(kb_id)?;
    let mut tx = pool.begin().await?;
    delete_chunks(&mut tx, &table, kb_id, path).await?;
    sqlx::query("DELETE FROM kb_files WHERE kb_id = ? AND path = ?").bind(kb_id).bind(path).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn delete_chunks(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    table: &str,
    kb_id: &str,
    path: &str,
) -> RagResult<()> {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM chunks WHERE kb_id = ? AND path = ?")
        .bind(kb_id)
        .bind(path)
        .fetch_all(&mut **tx)
        .await?;
    for id in ids {
        sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE rowid = ?"))).bind(id).execute(&mut **tx).await?;
    }
    sqlx::query("DELETE FROM chunks WHERE kb_id = ? AND path = ?").bind(kb_id).bind(path).execute(&mut **tx).await?;
    Ok(())
}

/// Remplace atomiquement tous les chunks d'un fichier et enregistre son empreinte.
pub async fn replace_file(
    pool: &SqlitePool,
    kb_id: &str,
    path: &str,
    hash: &str,
    chunks: &[Chunk],
    vectors: &[Vec<f32>],
) -> RagResult<()> {
    let table = vec_table(kb_id)?;
    let mut tx = pool.begin().await?;
    delete_chunks(&mut tx, &table, kb_id, path).await?;
    for (chunk, vector) in chunks.iter().zip(vectors) {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO chunks (kb_id, path, start_line, end_line, content) VALUES (?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(kb_id)
        .bind(path)
        .bind(i64::try_from(chunk.start_line).unwrap_or(i64::MAX))
        .bind(i64::try_from(chunk.end_line).unwrap_or(i64::MAX))
        .bind(&chunk.content)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(sqlx::AssertSqlSafe(format!("INSERT INTO {table}(rowid, embedding) VALUES (?, ?)")))
            .bind(id)
            .bind(encode(vector))
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "INSERT INTO kb_files (kb_id, path, hash) VALUES (?, ?, ?) \
         ON CONFLICT(kb_id, path) DO UPDATE SET hash = excluded.hash",
    )
    .bind(kb_id)
    .bind(path)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn file_hashes(pool: &SqlitePool, kb_id: &str) -> RagResult<Vec<(String, String)>> {
    let rows = sqlx::query("SELECT path, hash FROM kb_files WHERE kb_id = ?").bind(kb_id).fetch_all(pool).await?;
    rows.iter().map(|r| Ok((r.try_get("path")?, r.try_get("hash")?))).collect()
}

/// Les `k` chunks les plus proches du vecteur de requête.
pub async fn search(pool: &SqlitePool, kb_id: &str, query: &[f32], k: usize) -> RagResult<Vec<Hit>> {
    let table = vec_table(kb_id)?;
    let matches = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT rowid, distance FROM {table} WHERE embedding MATCH ? AND k = ? ORDER BY distance"
    )))
    .bind(encode(query))
    .bind(i64::try_from(k).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await?;

    let mut hits = Vec::with_capacity(matches.len());
    for m in matches {
        let (id, distance): (i64, f64) = (m.try_get("rowid")?, m.try_get("distance")?);
        let row = sqlx::query("SELECT path, start_line, end_line, content FROM chunks WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
        if let Some(r) = row {
            hits.push(Hit {
                kb_id: kb_id.to_owned(),
                path: r.try_get("path")?,
                start_line: r.try_get("start_line")?,
                end_line: r.try_get("end_line")?,
                content: r.try_get("content")?,
                distance,
            });
        }
    }
    Ok(hits)
}
