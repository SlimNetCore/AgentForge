#![allow(clippy::unwrap_used, clippy::expect_used)]

use forge_db::Db;
use sqlx::Row;

fn blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

#[tokio::test]
async fn vec0_knn_search_works() {
    let db = Db::open_in_memory().await.unwrap();
    let pool = db.pool();
    sqlx::query("CREATE VIRTUAL TABLE v USING vec0(embedding float[3])").execute(pool).await.unwrap();
    for (id, v) in [(1_i64, [1.0_f32, 0.0, 0.0]), (2, [0.0, 1.0, 0.0]), (3, [0.9, 0.1, 0.0])] {
        sqlx::query("INSERT INTO v(rowid, embedding) VALUES (?, ?)").bind(id).bind(blob(&v)).execute(pool).await.unwrap();
    }
    let rows = sqlx::query("SELECT rowid, distance FROM v WHERE embedding MATCH ? AND k = 2 ORDER BY distance")
        .bind(blob(&[1.0, 0.0, 0.0]))
        .fetch_all(pool)
        .await
        .unwrap();
    let ids: Vec<i64> = rows.iter().map(|r| r.get("rowid")).collect();
    assert_eq!(ids, vec![1, 3]);
}
