//! Connexion SQLite : mode WAL, clés étrangères, migrations au démarrage.

use std::str::FromStr;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{ConnectOptions, Connection, SqlitePool};
use tower_sessions::SessionStore;
use tower_sessions::session::{Id, Record};
use tower_sessions::session_store;
use tower_sessions_sqlx_store::SqliteStore;

/// Nom de la table des sessions, gérée par tower-sessions.
const SESSIONS_TABLE: &str = "sessions";

pub async fn connect(database_url: &str) -> anyhow::Result<SqlitePool> {
    let options = options(database_url)?;

    migrate(&options).await?;

    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?;
    session_store(&pool).migrate().await?;

    Ok(pool)
}

/// Les réglages de chaque connexion à la base.
pub fn options(database_url: &str) -> anyhow::Result<SqliteConnectOptions> {
    Ok(SqliteConnectOptions::from_str(database_url)?
        .create_if_missing(true)
        // WAL : les lectures ne bloquent pas l'écriture en cours, et inversement.
        .journal_mode(SqliteJournalMode::Wal)
        // NORMAL est sûr en WAL (pas de corruption) et évite un fsync par transaction.
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        // L'image Docker n'a pas de /tmp : les tris volumineux restent en mémoire.
        .pragma("temp_store", "memory")
        // Ce qui est effacé ou réécrit est mis à zéro : l'ancien clair d'une
        // note ne reste pas dans les pages libres (notes chiffrées, 0051).
        .pragma("secure_delete", "on")
        .busy_timeout(Duration::from_secs(5)))
}

/// Applique les migrations sur une connexion à part, clés étrangères
/// désactivées : SQLite l'exige pour reconstruire une table référencée par
/// d'autres (sinon `DROP TABLE` efface en cascade tout ce qui la référence,
/// voir 0007_espaces_libres.sql). Le réglage doit être pris à l'ouverture de
/// la connexion : `PRAGMA foreign_keys` est sans effet dans une transaction,
/// et sqlx en ouvre une par migration.
///
/// Conséquence pour qui écrit une migration : elle ne profite pas des
/// cascades, et doit supprimer elle-même les lignes qui dépendent de celles
/// qu'elle efface. `foreign_key_check` vérifie ensuite qu'aucune référence
/// n'est cassée.
async fn migrate(options: &SqliteConnectOptions) -> anyhow::Result<()> {
    let mut conn = options.clone().foreign_keys(false).connect().await?;
    sqlx::migrate!().run(&mut conn).await?;
    // rowid est NULL pour une table WITHOUT ROWID (note_tags).
    let broken: Vec<(String, Option<i64>)> =
        sqlx::query_as(r#"SELECT "table", rowid FROM pragma_foreign_key_check"#)
            .fetch_all(&mut conn)
            .await?;
    // Isolement des organisations (0052) : aucun accès à un espace ne croise
    // deux organisations. Les déclencheurs l'empêchent ; une ligne ici veut
    // dire une base touchée à la main : on ne démarre pas dessus.
    let crossed = crate::organisations::croisements(&mut conn).await?;
    conn.close().await?;
    if let Some((table, _)) = broken.first() {
        anyhow::bail!(
            "références cassées après les migrations : {} ligne(s), dont une dans {table}",
            broken.len()
        );
    }
    if let Some((user, space)) = crossed.first() {
        anyhow::bail!(
            "isolement des organisations rompu : {} accès croisé(s), dont le compte {user} dans l'espace {space}",
            crossed.len()
        );
    }
    Ok(())
}

pub fn session_store(pool: &SqlitePool) -> SqliteStore {
    SqliteStore::new(pool.clone())
        .with_table_name(SESSIONS_TABLE)
        .expect("nom de table de sessions valide")
}

/// Le magasin des requêtes du site : celui de la bibliothèque, sauf `save`, qui
/// n'écrit que sur une ligne existante. Une session neuve ou qui change
/// d'identifiant passe par `create`.
#[derive(Clone, Debug)]
pub struct Sessions {
    store: SqliteStore,
    pool: SqlitePool,
}

impl Sessions {
    pub fn new(pool: &SqlitePool) -> Self {
        Self {
            store: session_store(pool),
            pool: pool.clone(),
        }
    }
}

#[async_trait::async_trait]
impl SessionStore for Sessions {
    async fn create(&self, record: &mut Record) -> session_store::Result<()> {
        self.store.create(record).await
    }

    async fn save(&self, record: &Record) -> session_store::Result<()> {
        let data = rmp_serde::to_vec(record)
            .map_err(|error| session_store::Error::Encode(error.to_string()))?;
        sqlx::query("UPDATE sessions SET data = ?, expiry_date = ? WHERE id = ?")
            .bind(data)
            .bind(record.expiry_date)
            .bind(record.id.to_string())
            .execute(&self.pool)
            .await
            .map_err(|error| session_store::Error::Backend(error.to_string()))?;
        Ok(())
    }

    async fn load(&self, id: &Id) -> session_store::Result<Option<Record>> {
        self.store.load(id).await
    }

    async fn delete(&self, id: &Id) -> session_store::Result<()> {
        self.store.delete(id).await
    }
}
