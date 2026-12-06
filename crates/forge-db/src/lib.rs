//! Persistance SQLite : connexion, migrations et repositories.

pub mod agents;
pub mod assistant;
pub mod audit;
pub mod error;
pub mod insights;
pub mod access;
pub mod activity;
pub mod kb_conversations;
pub mod knowledge;
pub mod messages;
pub mod pipelines;
pub mod settings;
pub mod shared_memory;
pub mod skills;
pub mod snapshots;
pub mod steps;
pub mod tasks;
pub mod users;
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

/// La table `agents` d'origine limitait `provider` à trois valeurs par une contrainte CHECK, que SQLite ne
/// sait pas modifier : la table est reconstruite une fois, sans cette contrainte (le type Rust `LlmProvider`
/// valide déjà la valeur). Ajouter un fournisseur ne demande donc plus de toucher à la base.
///
/// Les clés étrangères sont coupées le temps de l'opération : sinon supprimer l'ancienne table effacerait en
/// cascade tout ce qui référence un agent. C'est la procédure documentée par SQLite ; elle ne peut pas vivre
/// dans une migration, car ce réglage est sans effet à l'intérieur d'une transaction.
async fn relax_provider_check(pool: &SqlitePool) -> DbResult<()> {
    let (sql,): (String,) = sqlx::query_as("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'agents'").fetch_one(pool).await?;
    if !sql.contains("provider IN") {
        return Ok(());
    }
    let mut conn = pool.acquire().await?;
    sqlx::query("PRAGMA foreign_keys = OFF").execute(&mut *conn).await?;
    let rebuilt = async {
        let mut tx = sqlx::Connection::begin(&mut *conn).await?;
        sqlx::query(
            "CREATE TABLE agents_new (
                id             TEXT PRIMARY KEY NOT NULL,
                name           TEXT NOT NULL,
                role           TEXT NOT NULL,
                system_prompt  TEXT NOT NULL DEFAULT '',
                provider       TEXT NOT NULL,
                model          TEXT NOT NULL,
                temperature    REAL NOT NULL DEFAULT 0.2,
                max_iterations INTEGER NOT NULL DEFAULT 10 CHECK (max_iterations > 0),
                pos_x          REAL NOT NULL DEFAULT 0,
                pos_y          REAL NOT NULL DEFAULT 0,
                created_at     TEXT NOT NULL,
                updated_at     TEXT NOT NULL,
                version        INTEGER NOT NULL DEFAULT 1
            )",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO agents_new (id, name, role, system_prompt, provider, model, temperature, max_iterations, pos_x, pos_y, created_at, updated_at, version)
             SELECT id, name, role, system_prompt, provider, model, temperature, max_iterations, pos_x, pos_y, created_at, updated_at, version FROM agents",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("DROP TABLE agents").execute(&mut *tx).await?;
        sqlx::query("ALTER TABLE agents_new RENAME TO agents").execute(&mut *tx).await?;
        // Aucune référence ne doit être orpheline après l'échange ; sinon tout est annulé.
        let broken = sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await?;
        if !broken.is_empty() {
            return Err(sqlx::Error::Protocol(format!("agents rebuild left {} broken foreign key(s)", broken.len())));
        }
        tx.commit().await
    }
    .await;
    // Rétabli dans tous les cas : la connexion retourne dans le pool.
    sqlx::query("PRAGMA foreign_keys = ON").execute(&mut *conn).await?;
    rebuilt?;
    tracing::info!("agents table rebuilt without the provider CHECK constraint");
    Ok(())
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
        relax_provider_check(&pool).await?;
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Nombre d'agents et de pipelines : sert à vérifier au démarrage que la base contient bien des données.
    pub async fn content_counts(&self) -> DbResult<(i64, i64)> {
        let agents: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM agents").fetch_one(&self.pool).await?;
        let pipelines: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM pipelines").fetch_one(&self.pool).await?;
        Ok((agents.0, pipelines.0))
    }

    /// Écrit une copie cohérente et autonome de la base dans `dest` (qui ne doit pas exister).
    pub async fn snapshot_into(&self, dest: &Path) -> DbResult<()> {
        sqlx::query("VACUUM INTO ?").bind(dest.to_string_lossy().as_ref()).execute(&self.pool).await?;
        Ok(())
    }
}

/// Nombre d'agents et de pipelines d'un fichier de base (ouvert en lecture seule), sans le toucher.
pub async fn file_content_counts(path: &Path) -> DbResult<(i64, i64)> {
    use sqlx::Connection;
    let opts = SqliteConnectOptions::new().filename(path).read_only(true);
    let mut conn = sqlx::SqliteConnection::connect_with(&opts).await?;
    let agents: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM agents").fetch_one(&mut conn).await?;
    let pipelines: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM pipelines").fetch_one(&mut conn).await?;
    Ok((agents.0, pipelines.0))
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
