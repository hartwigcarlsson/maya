//! Systemdatabasen `maya.db`: öppning, migrationer och connection pools.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use sqlx::{
    Sqlite, SqlitePool, Transaction,
    migrate::{MigrateError, Migrator},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

const FILE_NAME: &str = "maya.db";
const READ_CONNECTIONS: u32 = 4;
static MIGRATOR: Migrator = sqlx::migrate!();

/// Varför databasen inte gick att öppna.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("datakatalogen {} går inte att skriva i: {source}", path.display())]
    DataDir { path: PathBuf, source: io::Error },
    #[error("databasen {} går inte att öppna: {source}", path.display())]
    Connect { path: PathBuf, source: sqlx::Error },
    #[error("databasen {} går inte att migrera: migration {version} har ändrats efter att den kördes", path.display())]
    ChangedMigration { path: PathBuf, version: i64 },
    #[error("databasen {} går inte att migrera: {source}", path.display())]
    Migrate { path: PathBuf, source: MigrateError },
}

/// En öppen databas med en pool för skrivning och en read-only för läsning.
#[derive(Clone, Debug)]
pub struct Database {
    path: PathBuf,
    write: SqlitePool,
    read: SqlitePool,
}

impl Database {
    /// Öppnar databasen i `data_dir`, skapar det som saknas och kör nya migrationer.
    pub async fn open(data_dir: &Path) -> Result<Self, OpenError> {
        ensure_writable(data_dir).map_err(|source| OpenError::DataDir {
            path: data_dir.to_owned(),
            source,
        })?;

        let path = data_dir.join(FILE_NAME);
        let connect_error = |source| OpenError::Connect {
            path: path.clone(),
            source,
        };
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            // FULL: en bekräftad skrivning ska överleva ett strömavbrott.
            .synchronous(SqliteSynchronous::Full)
            .busy_timeout(Duration::from_millis(5000));

        // SQLite tillåter en skrivare åt gången. Med en enda connection köar skrivningarna
        // i programmet i stället för att misslyckas i databasen.
        let write = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options.clone().create_if_missing(true))
            .await
            .map_err(connect_error)?;
        if let Err(error) = MIGRATOR.run(&write).await {
            return Err(match error {
                MigrateError::VersionMismatch(version) => {
                    OpenError::ChangedMigration { path, version }
                }
                source => OpenError::Migrate { path, source },
            });
        }

        let read = SqlitePoolOptions::new()
            .max_connections(READ_CONNECTIONS)
            .connect_with(options.read_only(true))
            .await
            .map_err(connect_error)?;

        Ok(Self { path, write, read })
    }

    /// Databasfilens sökväg.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Inleder en skrivtransaktion. Anropen köar här tills den enda skrivande connection är ledig.
    pub async fn begin_write(&self) -> sqlx::Result<Transaction<'static, Sqlite>> {
        self.write.begin_with("BEGIN IMMEDIATE").await
    }

    pub(crate) fn read(&self) -> &SqlitePool {
        &self.read
    }

    /// Väntar in pågående arbete och stänger alla connections.
    pub async fn close(&self) {
        self.read.close().await;
        self.write.close().await;
    }
}

/// Skapar katalogen om den saknas och prövar att det går att skapa filer i den.
/// SQLite säger bara "unable to open database file" när det inte går.
fn ensure_writable(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let probe = dir.join(".maya-write-probe");
    File::create(&probe)?;
    fs::remove_file(&probe)
}

#[cfg(test)]
mod tests {
    use sqlx::{Row, SqliteConnection};
    use tempfile::tempdir;

    use super::*;
    use crate::system_status;

    #[tokio::test]
    async fn creates_database_in_empty_dir() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("nested/data");

        let db = Database::open(&data_dir).await.unwrap();

        assert_eq!(db.path(), data_dir.join("maya.db"));
        assert!(db.path().is_file());
        assert_eq!(system_status(&db).await.unwrap().schema_version, 3);
    }

    #[tokio::test]
    async fn reopen_keeps_instance_id() {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();
        let first = system_status(&db).await.unwrap();
        db.close().await;

        let db = Database::open(dir.path()).await.unwrap();
        let second = system_status(&db).await.unwrap();

        assert_eq!(first.instance_id, second.instance_id);
        assert_eq!(first.created_at, second.created_at);
    }

    #[tokio::test]
    async fn connections_have_required_pragmas() {
        async fn assert_pragmas(conn: &mut SqliteConnection) {
            let row = sqlx::query(
                "SELECT journal_mode, foreign_keys, synchronous, timeout
                 FROM pragma_journal_mode, pragma_foreign_keys, pragma_synchronous, pragma_busy_timeout",
            )
            .fetch_one(conn)
            .await
            .unwrap();
            assert_eq!(row.get::<String, _>(0), "wal");
            assert_eq!(row.get::<i64, _>(1), 1, "foreign_keys");
            assert_eq!(row.get::<i64, _>(2), 2, "synchronous");
            assert_eq!(row.get::<i64, _>(3), 5000, "busy_timeout");
        }
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();

        // Alla hålls öppna samtidigt, annars skulle samma connection kunna prövas flera gånger.
        let mut held = Vec::new();
        for _ in 0..READ_CONNECTIONS {
            held.push(db.read.acquire().await.unwrap());
        }
        for conn in &mut held {
            assert_pragmas(conn).await;
        }
        assert_pragmas(&mut db.write.acquire().await.unwrap()).await;
        assert_eq!(db.write.options().get_max_connections(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn write_pool_queues_concurrent_writes() {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();
        let mut tx = db.begin_write().await.unwrap();
        sqlx::query("CREATE TABLE counter (value INTEGER NOT NULL) STRICT")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO counter VALUES (0)")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let writers: Vec<_> = (0..50)
            .map(|_| {
                let db = db.clone();
                tokio::spawn(async move {
                    let mut tx = db.begin_write().await?;
                    let value: i64 = sqlx::query_scalar("SELECT value FROM counter")
                        .fetch_one(&mut *tx)
                        .await?;
                    tokio::task::yield_now().await;
                    sqlx::query("UPDATE counter SET value = ?")
                        .bind(value + 1)
                        .execute(&mut *tx)
                        .await?;
                    tx.commit().await
                })
            })
            .collect();
        for writer in writers {
            writer.await.unwrap().unwrap();
        }

        let value: i64 = sqlx::query_scalar("SELECT value FROM counter")
            .fetch_one(&db.read)
            .await
            .unwrap();
        assert_eq!(value, 50);
    }

    /// En transaktion som inleds med `BEGIN IMMEDIATE` tar skrivlåset direkt, före första skrivningen.
    #[tokio::test]
    async fn write_pool_takes_the_lock_immediately() {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();
        let _tx = db.begin_write().await.unwrap();

        let other = SqlitePoolOptions::new()
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(db.path())
                    .busy_timeout(Duration::ZERO),
            )
            .await
            .unwrap();
        let error = other.begin_with("BEGIN IMMEDIATE").await.unwrap_err();

        assert!(error.to_string().contains("locked"), "{error}");
    }

    #[tokio::test]
    async fn write_pool_is_the_only_one_that_can_write() {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();

        let error = sqlx::query("UPDATE instance SET instance_id = 'x'")
            .execute(&db.read)
            .await
            .unwrap_err();

        assert!(error.to_string().contains("readonly"), "{error}");
    }

    #[tokio::test]
    async fn schema_has_only_strict_tables() {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();

        let loose: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM pragma_table_list
             WHERE schema = 'main' AND type = 'table' AND strict = 0 AND name NOT LIKE 'sqlite!_%' ESCAPE '!'",
        )
        .fetch_all(&db.read)
        .await
        .unwrap();

        // Den enda tabellen som Maya inte skapar själv.
        assert_eq!(loose, ["_sqlx_migrations"]);

        let strict: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM pragma_table_list
             WHERE schema = 'main' AND type = 'table' AND strict = 1 ORDER BY name",
        )
        .fetch_all(&db.read)
        .await
        .unwrap();
        assert_eq!(
            strict,
            [
                "account_event",
                "instance",
                "organisation",
                "organisation_user",
                "passkey",
                "registration_code",
                "session",
                "user_account",
            ]
        );
    }

    #[tokio::test]
    async fn schema_keeps_exactly_one_instance() {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();

        for statement in [
            "INSERT INTO instance VALUES (1, 'x', 'x')",
            "INSERT INTO instance VALUES (2, 'x', 'x')",
            "DELETE FROM instance",
        ] {
            let result = sqlx::query(statement).execute(&db.write).await;
            assert!(result.is_err(), "{statement} gick igenom");
        }
    }

    #[tokio::test]
    async fn changed_migration_is_rejected() {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();
        sqlx::query("UPDATE _sqlx_migrations SET checksum = x'00' WHERE version = 1")
            .execute(&db.write)
            .await
            .unwrap();
        db.close().await;

        let error = Database::open(dir.path()).await.unwrap_err();

        assert!(error.to_string().contains("migration 1 "), "{error}");
    }

    #[tokio::test]
    async fn unwritable_data_dir_is_reported() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("file");
        File::create(&file).unwrap();

        let error = Database::open(&file).await.unwrap_err();

        assert!(matches!(error, OpenError::DataDir { .. }), "{error}");
    }
}
