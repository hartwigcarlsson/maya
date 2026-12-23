//! Räkenskapsår över det riktiga programmet (krav Q4 och Q5).

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    time::{Duration, Instant},
};

use common::{Server, file_names, maya, schema_version, step_4_data_dir};

/// En fil från steg 4 får schemaversion 2 när servern startar, och en kopia görs först
/// (krav D20, D22 och acceptanstestets punkt 1).
#[tokio::test]
async fn step_4_file_is_migrated() {
    let step4 = step_4_data_dir().await;
    let path = step4.data_dir.path().join(format!("org/{}.db", step4.id));
    assert_eq!(schema_version(&path).await, 1);

    let server = Server::start_in(step4.data_dir, &[]);

    let data_dir = server.data_dir.path();
    assert_eq!(schema_version(&path).await, 2);
    let copies = file_names(&data_dir.join("kopior/org"));
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(
        copies[0].starts_with(&format!("{}.schema1.", step4.id)),
        "{copies:?}"
    );
    let copy = data_dir.join("kopior/org").join(&copies[0]);
    assert_eq!(schema_version(&copy).await, 1);
    let url = format!("sqlite://{}", path.display());
    let mut conn = <sqlx::SqliteConnection as sqlx::Connection>::connect(&url)
        .await
        .unwrap();
    let row: (String, String, String) =
        sqlx::query_as("SELECT id, organisationsnummer, name FROM organisation")
            .fetch_one(&mut conn)
            .await
            .unwrap();
    assert_eq!(
        row,
        (
            step4.id.clone(),
            "5566778899".to_owned(),
            "Exempelbolaget AB".to_owned()
        )
    );
}

/// Går kopian inte att skriva avslutas servern utan att migrera filen (krav D22 och
/// acceptanstestets punkt 13).
#[tokio::test]
async fn unwritable_copy_stops_the_server() {
    let step4 = step_4_data_dir().await;
    let data_dir = step4.data_dir.path();
    let path = data_dir.join(format!("org/{}.db", step4.id));
    let copies = data_dir.join("kopior");
    fs::create_dir(&copies).unwrap();
    fs::set_permissions(&copies, fs::Permissions::from_mode(0o555)).unwrap();

    let output = exit_output(maya(data_dir));

    fs::set_permissions(&copies, fs::Permissions::from_mode(0o755)).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(&format!("maya avbröts: företagets fil {}", path.display())),
        "{stderr}"
    );
    assert!(!stderr.contains("nås på http"), "{stderr}");
    assert_eq!(schema_version(&path).await, 1);
    assert!(file_names(&copies.join("org")).is_empty());
}

/// Kopiorna räknas inte som filer utan rad i registret (krav D23).
#[tokio::test]
async fn copies_are_not_orphans() {
    let step4 = step_4_data_dir().await;
    let server = Server::start_in(step4.data_dir, &[]);
    assert_eq!(
        file_names(&server.data_dir.path().join("kopior/org")).len(),
        1
    );
    let data_dir = server.into_data_dir();

    let server = Server::start_in(data_dir, &[]);

    let log = server.log();
    assert!(!log.contains("har ingen rad i registret"), "{log}");
    assert_eq!(
        file_names(&server.data_dir.path().join("kopior/org")).len(),
        1
    );
}

/// Hur lång tid starten tar med 200 filer från steg 4, med och utan nya migrationer (risk R4).
/// Mäter bara: `cargo test --release -- --ignored start_time_with_many_files --nocapture`.
#[tokio::test]
#[ignore = "mäter tiden, körs för hand"]
async fn start_time_with_many_files() {
    let step4 = step_4_data_dir().await;
    let data_dir = step4.data_dir.path();
    let template = data_dir.join(format!("org/{}.db", step4.id));
    // Filen fylls till 1 MB med en tabell som migrationerna inte rör.
    let url = format!("sqlite://{}", template.display());
    let mut conn = <sqlx::SqliteConnection as sqlx::Connection>::connect(&url)
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TABLE fyllnad (data BLOB) STRICT;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 256)
         INSERT INTO fyllnad SELECT randomblob(4000) FROM n;
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::Connection::close(conn).await.unwrap();
    println!(
        "en fil är {} kB",
        fs::metadata(&template).unwrap().len() / 1024
    );

    // 199 kopior av företaget med egna id och organisationsnummer i registret och i filen.
    let registry = format!("sqlite://{}", data_dir.join("maya.db").display());
    let mut maya_db = <sqlx::SqliteConnection as sqlx::Connection>::connect(&registry)
        .await
        .unwrap();
    for n in 1..200 {
        let id = format!("{:0>21}", n);
        let number = organisationsnummer(n);
        let path = data_dir.join(format!("org/{id}.db"));
        fs::copy(&template, &path).unwrap();
        let file = format!("sqlite://{}", path.display());
        let mut conn = <sqlx::SqliteConnection as sqlx::Connection>::connect(&file)
            .await
            .unwrap();
        // Identiteten är skyddad av en trigger, så raden byts med triggern borttagen.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "DROP TRIGGER organisation_identity_is_permanent;
             UPDATE organisation SET id = '{id}', organisationsnummer = '{number}';"
        )))
        .execute(&mut conn)
        .await
        .unwrap();
        sqlx::Connection::close(conn).await.unwrap();
        sqlx::query(
            "INSERT INTO organisation (id, organisationsnummer, name, registered_at, registered_by)
             VALUES (?, ?, 'Exempelbolaget AB', '2026-12-20T12:00:00Z', 1)",
        )
        .bind(&id)
        .bind(&number)
        .execute(&mut maya_db)
        .await
        .unwrap();
    }
    sqlx::Connection::close(maya_db).await.unwrap();

    let start = Instant::now();
    let server = Server::start_in(step4.data_dir, &[]);
    let with_migrations = start.elapsed();
    assert_eq!(
        file_names(&server.data_dir.path().join("kopior/org")).len(),
        200
    );
    let data_dir = server.into_data_dir();
    let start = Instant::now();
    let _server = Server::start_in(data_dir, &[]);
    let without = start.elapsed();
    println!("200 filer: {with_migrations:?} med nya migrationer, {without:?} utan");
    assert!(with_migrations < Duration::from_secs(60));
}

/// Ett giltigt organisationsnummer med löpnumret `n`, med kontrollsiffra enligt Luhn.
fn organisationsnummer(n: u32) -> String {
    let body = format!("556{n:06}");
    let sum: u32 = body
        .chars()
        .map(|c| c.to_digit(10).unwrap())
        .enumerate()
        .map(|(i, d)| {
            let d = if i % 2 == 0 { d * 2 } else { d };
            d / 10 + d % 10
        })
        .sum();
    format!("{body}{}", (10 - sum % 10) % 10)
}

/// Kör programmet tills det avslutas, högst 15 sekunder, och svarar med dess utdata. Ett
/// program som startar i stället stoppas, så att testet faller i stället för att hänga.
fn exit_output(mut command: std::process::Command) -> std::process::Output {
    let mut child = command.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().unwrap()
}
