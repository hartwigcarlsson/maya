//! Företagets egen fil, `org/<id>.db` i datakatalogen (krav D10–D15).
//!
//! Filen har egna migrationer och en rad med företagets id, organisationsnummer och namn, så
//! att den säger vilket företag den hör till även om den kopieras eller byter namn. Ingen
//! connection hålls öppen mellan registreringarna.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use sqlx::{
    Connection, SqliteConnection,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous},
};

use super::{OrganisationId, Organisationsnummer};

/// Företagens filer ligger i den här katalogen i datakatalogen.
pub(crate) const DIR: &str = "org";
/// Kopiorna av företagens filer före en migration, i datakatalogen (krav D22 och D23). Utanför
/// `org/`, så att kontrollen av filer utan rad i registret inte räknar dem.
pub(crate) const COPY_DIR: &str = "kopior/org";
/// Migrationerna för företagets fil, skilda från systemdatabasens (krav D11).
pub(crate) static MIGRATOR: Migrator = sqlx::migrate!("./org_migrations");

/// Varför företagets fil inte gick att skapa.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("företagets fil {} finns redan", .0.display())]
    Exists(PathBuf),
    #[error("företagets fil {} går inte att skapa: {source}", path.display())]
    Create { path: PathBuf, source: io::Error },
    #[error("företagets fil {} går inte att skriva: {source}", path.display())]
    Write { path: PathBuf, source: sqlx::Error },
    #[error("företagets fil {} går inte att migrera: {source}", path.display())]
    Migrate {
        path: PathBuf,
        source: sqlx::migrate::MigrateError,
    },
}

/// `org/<id>.db` i `data_dir`.
pub(crate) fn path(data_dir: &Path, id: &OrganisationId) -> PathBuf {
    data_dir.join(DIR).join(format!("{id}.db"))
}

/// `kopior/org/<id>.schema<N>.<tid>.db` i `data_dir`, där `N` är filens schemaversion före
/// migrationen och tid är UTC som `20261222T120000Z` (krav D22).
pub(crate) fn copy_path(
    data_dir: &Path,
    id: &OrganisationId,
    version: i64,
    time: jiff::Timestamp,
) -> PathBuf {
    data_dir.join(COPY_DIR).join(format!(
        "{id}.schema{version}.{}.db",
        time.strftime("%Y%m%dT%H%M%SZ")
    ))
}

/// Samma inställningar som `maya.db` (D3 i spec 001), utan create: en fil som saknas skapas
/// aldrig av SQLite (krav D15).
///
/// `secure_delete` skriver över det som raderas, så att en borttagen leverantörs uppgifter inte
/// ligger kvar i filens bytes (krav V17 i spec 007). Den gäller per connection och är av i den
/// inbyggda SQLite.
pub(crate) fn options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(Duration::from_millis(5000))
        .pragma("secure_delete", "ON")
}

/// Skapar filen med exklusiv create, kör migrationerna och skriver företagets rad. Finns filen
/// redan ändras den inte (krav D13). Misslyckas något efter att filen skapats ligger den kvar,
/// och den som anropar städar.
pub(crate) async fn create(
    data_dir: PathBuf,
    id: OrganisationId,
    number: Organisationsnummer,
    name: String,
) -> Result<PathBuf, FileError> {
    let path = path(&data_dir, &id);
    if let Err(source) = fs::create_dir_all(data_dir.join(DIR)) {
        return Err(FileError::Create { path, source });
    }
    // sqlx har ingen exklusiv create. SQLite behandlar en tom fil som en ny databas.
    match File::create_new(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return Err(FileError::Exists(path));
        }
        Err(source) => return Err(FileError::Create { path, source }),
    }
    match write(&path, &id, &number, &name).await {
        Ok(()) => Ok(path),
        Err(error) => Err(error),
    }
}

/// Kör migrationerna och skriver raden i en ny, tom fil.
async fn write(
    path: &Path,
    id: &OrganisationId,
    number: &Organisationsnummer,
    name: &str,
) -> Result<(), FileError> {
    let mut conn = open(path)
        .await
        .map_err(|source| write_error(path, source))?;
    // `run` tar en `Acquire`, och då blir registreringens future inte `Send` ("implementation
    // of `Acquire` is not general enough"). sqlx har `run_direct` för det, med samma kontroller.
    if let Err(source) = MIGRATOR.run_direct(None, &mut conn, false).await {
        return Err(FileError::Migrate {
            path: path.to_owned(),
            source,
        });
    }
    sqlx::query("INSERT INTO organisation (id, organisationsnummer, name) VALUES (?, ?, ?)")
        .bind(id.as_str())
        .bind(number.digits())
        .bind(name)
        .execute(&mut conn)
        .await
        .map_err(|source| write_error(path, source))?;
    // Den sista connection som stängs checkpointar och tar bort -wal och -shm.
    conn.close()
        .await
        .map_err(|source| write_error(path, source))
}

fn write_error(path: &Path, source: sqlx::Error) -> FileError {
    FileError::Write {
        path: path.to_owned(),
        source,
    }
}

/// Tar bort filen med dess `-wal` och `-shm`. Anropas bara för en fil som inte finns i
/// registret (krav D13).
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let file = PathBuf::from(format!("{}{suffix}", path.display()));
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Öppnar en befintlig fil utan create.
pub(crate) async fn open(path: &Path) -> Result<SqliteConnection, sqlx::Error> {
    SqliteConnection::connect_with(&options(path)).await
}

#[cfg(test)]
mod tests {
    use sqlx::Row;
    use tempfile::tempdir;

    use super::*;

    fn example() -> (OrganisationId, Organisationsnummer) {
        (
            OrganisationId::parse("V1StGXR8_Z5jdHi6B-myT").unwrap(),
            Organisationsnummer::parse("556677-8899").unwrap(),
        )
    }

    #[tokio::test]
    async fn pragmas() {
        let dir = tempdir().unwrap();
        let (id, number) = example();
        let path = create(dir.path().to_owned(), id, number, "Exempel AB".to_owned())
            .await
            .unwrap();

        let mut conn = open(&path).await.unwrap();
        let row = sqlx::query(
            "SELECT journal_mode, foreign_keys, synchronous, timeout
             FROM pragma_journal_mode, pragma_foreign_keys, pragma_synchronous, pragma_busy_timeout",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert_eq!(row.get::<String, _>(0), "wal");
        assert_eq!(row.get::<i64, _>(1), 1, "foreign_keys");
        assert_eq!(row.get::<i64, _>(2), 2, "synchronous");
        assert_eq!(row.get::<i64, _>(3), 5000, "busy_timeout");
    }

    #[tokio::test]
    async fn open_never_creates() {
        let dir = tempdir().unwrap();
        let (id, _) = example();
        let missing = path(dir.path(), &id);
        fs::create_dir_all(missing.parent().unwrap()).unwrap();

        assert!(open(&missing).await.is_err());
        assert!(!missing.exists());
    }

    #[tokio::test]
    async fn cleanup_removes_wal_and_shm() {
        let dir = tempdir().unwrap();
        let (id, number) = example();
        let path = create(dir.path().to_owned(), id, number, "Exempel AB".to_owned())
            .await
            .unwrap();
        // En öppen connection i WAL-läge som har skrivit håller -wal och -shm kvar.
        let mut conn = open(&path).await.unwrap();
        sqlx::query("UPDATE organisation SET name = 'Annat AB'")
            .execute(&mut conn)
            .await
            .unwrap();
        let wal = PathBuf::from(format!("{}-wal", path.display()));
        let shm = PathBuf::from(format!("{}-shm", path.display()));
        assert!(wal.exists() && shm.exists());

        remove(&path).unwrap();

        for file in [&path, &wal, &shm] {
            assert!(!file.exists(), "{} finns kvar", file.display());
        }
        drop(conn);
        assert_eq!(fs::read_dir(dir.path().join(DIR)).unwrap().count(), 0);
    }

    /// Raderade värden skrivs över, så att de inte ligger kvar i filens bytes (krav V17 och W95 i
    /// spec 007).
    #[tokio::test]
    async fn deleted_values_are_overwritten() {
        let contains = |bytes: &[u8], text: &str| {
            bytes
                .windows(text.len())
                .any(|window| window == text.as_bytes())
        };
        let dir = tempdir().unwrap();
        let (id, number) = example();
        let path = create(dir.path().to_owned(), id, number, "Exempel AB".to_owned())
            .await
            .unwrap();
        let deleted = "raderas-".repeat(25);
        let kept = "behalls-".repeat(25);
        assert_eq!(deleted.len(), 200);

        let mut conn = open(&path).await.unwrap();
        sqlx::raw_sql(
            "CREATE TABLE prov (text TEXT NOT NULL); CREATE INDEX prov_text ON prov (text)",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        for text in [&deleted, &kept] {
            sqlx::query("INSERT INTO prov VALUES (?)")
                .bind(text)
                .execute(&mut conn)
                .await
                .unwrap();
        }
        conn.close().await.unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(contains(&bytes, &deleted) && contains(&bytes, &kept));

        let mut conn = open(&path).await.unwrap();
        sqlx::query("DELETE FROM prov WHERE text = ?")
            .bind(&deleted)
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();

        assert!(!PathBuf::from(format!("{}-wal", path.display())).exists());
        let bytes = fs::read(&path).unwrap();
        assert!(!contains(&bytes, &deleted), "det raderade finns i filen");
        assert!(contains(&bytes, &kept));
    }
}
