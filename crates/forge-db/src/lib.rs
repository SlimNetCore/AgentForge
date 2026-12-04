//! Persistance SQLite : connexion, migrations et repositories.

pub mod agents;
pub mod error;
pub mod knowledge;
pub mod messages;
pub mod pipelines;
pub mod settings;
pub mod skills;
pub mod steps;
pub mod tasks;
pub mod versions;

use std::path::Path;
use std::str::FromStr;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

pub use error::{DbError, DbResult};

#[derive(Debug, Clone)]
pub struct Db {
    pool: SqlitePool,
}

impl Db {
    /// Ouvre (ou crée) la base sur disque et applique les migrations.
    pub async fn open(path: &Path) -> DbResult<Self> {
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            // Avec le journal WAL, `NORMAL` reste sûr (pas de corruption) et évite une synchronisation
            // disque à chaque transaction : décisif pour l'indexation de grands corpus.
            .synchronous(SqliteSynchronous::Normal)
            // Une indexation écrit par gros lots : les autres écritures patientent au lieu d'échouer.
            .busy_timeout(std::time::Duration::from_secs(30))
            .pragma("cache_size", "-16000")
            .pragma("temp_store", "memory")
            .foreign_keys(true);
        Self::connect(opts, 8).await
    }

    /// Base en mémoire (tests). Une seule connexion : sinon chaque connexion aurait sa propre base.
    pub async fn open_in_memory() -> DbResult<Self> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        Self::connect(opts, 1).await
    }

    async fn connect(opts: SqliteConnectOptions, max_connections: u32) -> DbResult<Self> {
        register_sqlite_vec();
        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            .connect_with(opts)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}

/// Enregistre l'extension `sqlite-vec` (tables virtuelles `vec0`) pour toutes les connexions
/// SQLite créées ensuite dans le processus. Idempotent.
fn register_sqlite_vec() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: `sqlite3_vec_init` est le point d'entrée C d'extension SQLite exporté par la crate
        // `sqlite-vec` ; sa signature réelle est celle attendue par `sqlite3_auto_extension`
        // (le transmute n'ajuste que le type de pointeur déclaré côté Rust). L'appel se fait avant
        // l'ouverture de toute connexion, comme le documente sqlite-vec.
        unsafe {
            libsqlite3_sys::sqlite3_auto_extension(Some(std::mem::transmute::<
                *const (),
                unsafe extern "C" fn(
                    *mut libsqlite3_sys::sqlite3,
                    *mut *mut std::os::raw::c_char,
                    *const libsqlite3_sys::sqlite3_api_routines,
                ) -> std::os::raw::c_int,
            >(sqlite_vec::sqlite3_vec_init as *const ())));
        }
    });
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
