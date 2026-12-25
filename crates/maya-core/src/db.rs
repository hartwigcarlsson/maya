//! Systemdatabasen `maya.db`: öppning, migrationer och connection pools.

use std::{
    collections::HashSet,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use sqlx::{
    Connection, Sqlite, SqlitePool, Transaction,
    migrate::{MigrateError, Migrator},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use tracing::{info, warn};

use crate::organisation::{self, OrganisationId, Organisationsnummer};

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

/// Varför ett registrerat företags fil inte går att använda när servern startar (krav D11 och
/// D15). Meddelandet namnger filen.
#[derive(Debug, thiserror::Error)]
pub enum OrganisationFileError {
    #[error("registret i maya.db går inte att läsa: {0}")]
    Registry(#[from] organisation::ReadError),
    #[error("företagets fil {} saknas", .0.display())]
    Missing(PathBuf),
    #[error("företagets fil {} går inte att öppna: {source}", path.display())]
    Open { path: PathBuf, source: sqlx::Error },
    #[error("företagets fil {} går inte att migrera: migration {version} har ändrats efter att den kördes", path.display())]
    ChangedMigration { path: PathBuf, version: i64 },
    #[error("företagets fil {} går inte att migrera: {source}", path.display())]
    Migrate { path: PathBuf, source: MigrateError },
    #[error("företagets fil {} hör inte till företaget: {reason}", path.display())]
    Mismatch { path: PathBuf, reason: String },
    /// Kopian före migrationen gick inte att göra, och filen är inte migrerad (krav D22).
    #[error(
        "företagets fil {} går inte att kopiera till {} före migrationen, och den är inte migrerad: {source}",
        path.display(),
        copy.display()
    )]
    Copy {
        path: PathBuf,
        copy: PathBuf,
        source: Box<dyn std::error::Error + Send + Sync>,
    },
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

    /// Öppnar varje registrerat företags fil utan create, kör nya migrationer och kontrollerar
    /// att filen hör till företaget. Varnar för filer i `org/` som saknas i registret och låter
    /// dem ligga kvar (krav D11, D14 och D15). Görs när servern startar.
    pub async fn check_organisation_files(&self) -> Result<(), OrganisationFileError> {
        self.check_organisation_files_with(&organisation::FILE_MIGRATOR)
            .await
    }

    pub(crate) async fn check_organisation_files_with(
        &self,
        migrator: &Migrator,
    ) -> Result<(), OrganisationFileError> {
        let data_dir = self.path.parent().expect("maya.db ligger i datakatalogen");
        let mut registered_files = HashSet::new();
        for (id, number) in organisation::registered(self).await? {
            let path = organisation::file_path(data_dir, &id);
            check_organisation_file(data_dir, &path, &id, &number, migrator).await?;
            registered_files.insert(path);
        }

        // En fil utan rad i registret är en rest av en registrering som inte blev klar.
        // Bara filer som slutar på .db räknas: -wal och -shm hör till sin .db.
        let Ok(entries) = fs::read_dir(data_dir.join(organisation::FILE_DIR)) else {
            return Ok(());
        };
        let mut orphans: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "db"))
            .filter(|path| !registered_files.contains(path))
            .collect();
        orphans.sort();
        for orphan in orphans {
            warn!(
                "{} har ingen rad i registret. Filen ligger kvar och används inte.",
                orphan.display()
            );
        }
        Ok(())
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

/// Öppnar ett registrerat företags fil utan create, kopierar den om den har nya migrationer,
/// kör dem och kontrollerar att raden i filen har företagets id och organisationsnummer (krav
/// D11, D15 och D22).
async fn check_organisation_file(
    data_dir: &Path,
    path: &Path,
    id: &OrganisationId,
    number: &Organisationsnummer,
    migrator: &Migrator,
) -> Result<(), OrganisationFileError> {
    if !path.is_file() {
        return Err(OrganisationFileError::Missing(path.to_owned()));
    }
    let open_error = |source| OrganisationFileError::Open {
        path: path.to_owned(),
        source,
    };
    let mut conn = organisation::open_file(path).await.map_err(open_error)?;
    if let Some(version) = pending_from(&mut conn, migrator)
        .await
        .map_err(open_error)?
    {
        let copy = organisation::copy_path(data_dir, id, version, jiff::Timestamp::now());
        if let Err(source) = copy_file(&mut conn, &copy).await {
            let _ = conn.close().await;
            return Err(OrganisationFileError::Copy {
                path: path.to_owned(),
                copy,
                source,
            });
        }
        info!(
            organisation_id = %id,
            "{} är kopierad till {} före migrationen",
            path.display(),
            copy.display()
        );
    }
    // `run_direct` av samma skäl som när filen skapas, se organisation/file.rs.
    if let Err(error) = migrator.run_direct(None, &mut conn, false).await {
        return Err(match error {
            MigrateError::VersionMismatch(version) => OrganisationFileError::ChangedMigration {
                path: path.to_owned(),
                version,
            },
            source => OrganisationFileError::Migrate {
                path: path.to_owned(),
                source,
            },
        });
    }
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, organisationsnummer FROM organisation")
            .fetch_all(&mut conn)
            .await
            .map_err(open_error)?;
    conn.close().await.map_err(open_error)?;

    // Namnet jämförs inte, eftersom det senare ska ändras på två ställen.
    let reason = match rows.as_slice() {
        [(file_id, file_number)] if file_id == id.as_str() && file_number == number.digits() => {
            return Ok(());
        }
        [] => "raden i tabellen organisation saknas".to_owned(),
        [(file_id, _)] if file_id != id.as_str() => {
            format!("filen hör till företaget {file_id}")
        }
        [_] => "organisationsnumret i filen är ett annat än i registret".to_owned(),
        _ => format!("tabellen organisation har {} rader", rows.len()),
    };
    Err(OrganisationFileError::Mismatch {
        path: path.to_owned(),
        reason,
    })
}

/// Filens schemaversion om migratorn har migrationer som inte är körda mot den, annars `None`.
/// En fil utan tabellen för migrationer har version 0.
async fn pending_from(
    conn: &mut sqlx::SqliteConnection,
    migrator: &Migrator,
) -> sqlx::Result<Option<i64>> {
    let has_table: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(&mut *conn)
    .await?;
    let applied: Vec<i64> = if has_table {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
            .fetch_all(&mut *conn)
            .await?
    } else {
        Vec::new()
    };
    let pending = migrator
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .any(|migration| !applied.contains(&migration.version));
    Ok(pending.then(|| applied.iter().copied().max().unwrap_or(0)))
}

/// Kopierar filen med `VACUUM INTO`, utanför transaktion. Kopian är en konsekvent ögonblicksbild
/// av filen och synkas till disk innan migrationen körs (risk R4).
async fn copy_file(
    conn: &mut sqlx::SqliteConnection,
    copy: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    fs::create_dir_all(copy.parent().expect("kopian ligger i kopior/org"))?;
    let target = copy
        .to_str()
        .ok_or_else(|| format!("sökvägen {} är inte UTF-8", copy.display()))?;
    sqlx::query("VACUUM INTO ?")
        .bind(target)
        .execute(&mut *conn)
        .await?;
    Ok(())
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
    use crate::{organisation::OrganisationId, system_status};

    #[tokio::test]
    async fn creates_database_in_empty_dir() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("nested/data");

        let db = Database::open(&data_dir).await.unwrap();

        assert_eq!(db.path(), data_dir.join("maya.db"));
        assert!(db.path().is_file());
        assert_eq!(system_status(&db).await.unwrap().schema_version, 4);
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
                "oauth_client",
                "oauth_grant",
                "oauth_token",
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

    /// Ett registrerat företag med ett år och en händelse i filen, och en migrator med en
    /// migration till, 0005.
    struct Org {
        dir: tempfile::TempDir,
        db: Database,
        id: OrganisationId,
        migrator: Migrator,
    }

    impl Org {
        async fn new() -> Self {
            let dir = tempdir().unwrap();
            let db = Database::open(dir.path()).await.unwrap();
            let mut tx = db.begin_write().await.unwrap();
            sqlx::query(
                "INSERT INTO user_account (id, user_handle, email, name, created_at)
                 VALUES (1, '00000000-0000-4000-8000-000000000001', 'a@example.se', 'A',
                         '2026-12-20T12:00:00Z')",
            )
            .execute(&mut *tx)
            .await
            .unwrap();
            tx.commit().await.unwrap();
            let registered = crate::organisation::Organisations::new(&db)
                .register(crate::auth::UserId(1), "556677-8899", "Exempel AB")
                .await
                .unwrap();
            let migrations = dir.path().join("migrations");
            fs::create_dir(&migrations).unwrap();
            for name in [
                "0001_organisation.sql",
                "0002_rakenskapsar.sql",
                "0003_kontoplan.sql",
                "0004_leverantor.sql",
            ] {
                fs::copy(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("org_migrations")
                        .join(name),
                    migrations.join(name),
                )
                .unwrap();
            }
            fs::write(
                migrations.join("0005_test.sql"),
                "CREATE TABLE test (value INTEGER NOT NULL) STRICT;",
            )
            .unwrap();
            let migrator = Migrator::new(migrations.as_path()).await.unwrap();
            let org = Self {
                dir,
                db,
                id: registered.id,
                migrator,
            };
            let mut conn = org.conn(&org.path()).await;
            sqlx::raw_sql(
                "INSERT INTO foretagsform (id, form, svar, kalenderar) VALUES (1, 'aktiebolag', NULL, 0);
                 INSERT INTO rakenskapsar (start, slut, forsta) VALUES ('2025-07-15', '2026-06-30', 1);
                 INSERT INTO handelse (kind, start, slut, forsta, at, user_id, user_name)
                 VALUES ('skapat', '2025-07-15', '2026-06-30', 1, '2026-12-22T13:00:00Z', 1, 'A');",
            )
            .execute(&mut conn)
            .await
            .unwrap();
            conn.close().await.unwrap();
            org
        }

        fn path(&self) -> PathBuf {
            organisation::file_path(self.dir.path(), &self.id)
        }

        fn copies_dir(&self) -> PathBuf {
            self.dir.path().join(organisation::COPY_DIR)
        }

        fn copies(&self) -> Vec<PathBuf> {
            let Ok(entries) = fs::read_dir(self.copies_dir()) else {
                return Vec::new();
            };
            let mut copies: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
            copies.sort();
            copies
        }

        async fn conn(&self, path: &Path) -> SqliteConnection {
            SqliteConnection::connect(&format!("sqlite://{}", path.display()))
                .await
                .unwrap()
        }

        async fn version(&self, path: &Path) -> i64 {
            let mut conn = self.conn(path).await;
            let version = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
                .fetch_one(&mut conn)
                .await
                .unwrap();
            conn.close().await.unwrap();
            version
        }

        /// Raderna i organisation, rakenskapsar och handelse som text.
        async fn rows(&self, path: &Path) -> Vec<String> {
            let mut conn = self.conn(path).await;
            let rows = sqlx::query_scalar(
                "SELECT 'organisation ' || id || ' ' || organisationsnummer || ' ' || name FROM organisation
                 UNION ALL SELECT 'rakenskapsar ' || start || ' ' || slut || ' ' || forsta FROM rakenskapsar
                 UNION ALL SELECT 'handelse ' || kind || ' ' || start || ' ' || at || ' ' || user_name FROM handelse",
            )
            .fetch_all(&mut conn)
            .await
            .unwrap();
            conn.close().await.unwrap();
            rows
        }
    }

    /// En ny migration i `org_migrations` körs mot varje registrerat företags fil (krav D11),
    /// och filen kopieras först (krav D22).
    #[tokio::test]
    async fn start_runs_new_org_migrations() {
        let org = Org::new().await;
        let before = jiff::Timestamp::now().as_second();

        org.db
            .check_organisation_files_with(&org.migrator)
            .await
            .unwrap();

        let after = jiff::Timestamp::now().as_second();
        assert_eq!(org.version(&org.path()).await, 5);
        let copies = org.copies();
        assert_eq!(copies.len(), 1, "{copies:?}");
        let name = copies[0].file_name().unwrap().to_str().unwrap().to_owned();
        let prefix = format!("{}.schema4.", org.id);
        let time = name
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(".db"))
            .unwrap_or_else(|| panic!("{name}"));
        assert_eq!(time.len(), 16, "{name}");
        let time = jiff::tz::TimeZone::UTC
            .to_timestamp(jiff::civil::DateTime::strptime("%Y%m%dT%H%M%SZ", time).unwrap())
            .unwrap();
        assert!((before..=after).contains(&time.as_second()), "{name}");
    }

    /// Kopian har filens innehåll från före migrationen (krav D22, risk R4).
    #[tokio::test]
    async fn copy_matches_the_file() {
        let org = Org::new().await;
        let rows = org.rows(&org.path()).await;
        assert_eq!(rows.len(), 3, "{rows:?}");

        org.db
            .check_organisation_files_with(&org.migrator)
            .await
            .unwrap();

        let copy = &org.copies()[0];
        assert_eq!(org.version(copy).await, 4);
        assert_eq!(org.rows(copy).await, rows);
        let mut conn = org.conn(copy).await;
        let check: String = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(check, "ok");
        let tables: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = 'test'",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert_eq!(tables, 0, "kopian är gjord före migrationen");
    }

    /// Ingen kopia utan nya migrationer (krav D22).
    #[tokio::test]
    async fn copy_only_for_new_migrations() {
        let org = Org::new().await;
        // Registreringen och en kontroll med de vanliga migrationerna ger ingen kopia.
        assert!(!org.dir.path().join("kopior").exists());
        org.db.check_organisation_files().await.unwrap();
        assert!(!org.dir.path().join("kopior").exists());

        org.db
            .check_organisation_files_with(&org.migrator)
            .await
            .unwrap();
        assert_eq!(org.copies().len(), 1);

        for _ in 0..2 {
            org.db
                .check_organisation_files_with(&org.migrator)
                .await
                .unwrap();
        }
        assert_eq!(org.copies().len(), 1);
    }

    /// En kopia som inte går att göra stoppar migrationen (krav D22).
    #[tokio::test]
    async fn unwritable_copy_stops_the_migration() {
        use std::os::unix::fs::PermissionsExt;

        for dir in ["kopior", "kopior/org"] {
            let org = Org::new().await;
            let dir = org.dir.path().join(dir);
            fs::create_dir_all(&dir).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();

            let error = org
                .db
                .check_organisation_files_with(&org.migrator)
                .await
                .unwrap_err();

            fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(
                matches!(error, OrganisationFileError::Copy { .. }),
                "{error}"
            );
            let message = error.to_string();
            assert!(
                message.contains(&org.path().display().to_string()),
                "{message}"
            );
            assert_eq!(org.version(&org.path()).await, 4, "{}", dir.display());
            assert!(org.copies().is_empty());
        }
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
