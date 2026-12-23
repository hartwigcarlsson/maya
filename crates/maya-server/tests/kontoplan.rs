//! Kontoplanen över det riktiga programmet (krav Q5 i spec 006).

mod common;

use std::path::Path;

use common::{Server, file_names, schema_version, step_5_data_dir};
use sqlx::{Connection, SqliteConnection};

/// Raderna i företagets tabeller från steg 5, som text.
async fn step_5_rows(path: &Path) -> Vec<String> {
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let rows = sqlx::query_scalar(
        "SELECT 'organisation ' || id || ' ' || organisationsnummer || ' ' || name FROM organisation
         UNION ALL
         SELECT 'foretagsform ' || form || ' ' || coalesce(svar, '-') || ' ' || kalenderar
         FROM foretagsform
         UNION ALL
         SELECT 'rakenskapsar ' || start || ' ' || slut || ' ' || forsta || ' '
                || coalesce(stangt_at, '-') FROM rakenskapsar
         UNION ALL
         SELECT 'handelse ' || id || ' ' || kind || ' ' || coalesce(form, '-') || ' '
                || coalesce(start, '-') || ' ' || coalesce(slut, '-') || ' ' || at || ' '
                || user_id || ' ' || user_name FROM handelse ORDER BY 1",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    rows
}

async fn count(path: &Path, table: &str) -> i64 {
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let count = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    count
}

/// En fil från steg 5 får schemaversion 3 när servern startar, med en kopia först, och raderna i
/// organisation, foretagsform, rakenskapsar och handelse är lika före och efter (krav D25, Q5 och
/// acceptanstestets punkt 1).
#[tokio::test]
async fn step_5_file_is_migrated() {
    let step5 = step_5_data_dir().await;
    let path = step5.data_dir.path().join(format!("org/{}.db", step5.id));
    assert_eq!(schema_version(&path).await, 2);
    let before = step_5_rows(&path).await;
    assert_eq!(before.len(), 5, "{before:?}");

    let server = Server::start_in(step5.data_dir, &[]);

    let data_dir = server.data_dir.path();
    assert_eq!(schema_version(&path).await, 3);
    let copies = file_names(&data_dir.join("kopior/org"));
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(
        copies[0].starts_with(&format!("{}.schema2.", step5.id)),
        "{copies:?}"
    );
    let copy = data_dir.join("kopior/org").join(&copies[0]);
    assert_eq!(schema_version(&copy).await, 2);
    assert_eq!(step_5_rows(&copy).await, before);
    assert_eq!(step_5_rows(&path).await, before);
    for table in [
        "kontoplan",
        "kontogrupp",
        "konto",
        "kontohandelse",
        "forslag",
        "forslag_andring",
    ] {
        assert_eq!(count(&path, table).await, 0, "{table}");
    }
    let log = server.log();
    assert!(log.contains("är kopierad till"), "{log}");
}
