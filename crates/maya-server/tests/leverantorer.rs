//! Leverantörerna över det riktiga programmet (krav Q4 i spec 007).

mod common;

use std::path::Path;

use common::{Server, file_names, schema_version, step_6_data_dir};
use sqlx::{Column, Connection, Row, SqliteConnection, ValueRef};

/// Tabellerna i företagets fil från steg 3 till 6.
const TABLES: [&str; 10] = [
    "foretagsform",
    "forslag",
    "forslag_andring",
    "handelse",
    "konto",
    "kontogrupp",
    "kontohandelse",
    "kontoplan",
    "organisation",
    "rakenskapsar",
];

/// Alla rader i `tables`, med tabellens och kolumnernas namn, som text.
async fn all_rows(path: &Path, tables: &[&str]) -> Vec<String> {
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let mut all = Vec::new();
    for table in tables {
        let query = format!("SELECT * FROM {table} ORDER BY 1, 2");
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .fetch_all(&mut conn)
            .await
            .unwrap();
        for row in rows {
            let values: Vec<String> = row
                .columns()
                .iter()
                .map(|column| {
                    let index = column.ordinal();
                    let value = if row.try_get_raw(index).unwrap().is_null() {
                        "NULL".to_owned()
                    } else {
                        row.try_get_unchecked::<String, _>(index).unwrap()
                    };
                    format!("{}={value}", column.name())
                })
                .collect();
            all.push(format!("{table} {}", values.join(" ")));
        }
    }
    conn.close().await.unwrap();
    all
}

/// En fil från steg 6 får version 4 vid starten, med en kopia från före migrationen. Raderna i
/// alla tabeller från steg 3 till 6 är lika före och efter, och de nya tabellerna är tomma
/// (krav D30, Q4 och acceptanstestets punkt 1).
#[tokio::test]
async fn step_6_file_is_migrated() {
    let step6 = step_6_data_dir().await;
    let path = step6.data_dir.path().join(format!("org/{}.db", step6.id));
    assert_eq!(schema_version(&path).await, 3);
    let before = all_rows(&path, &TABLES).await;
    for table in TABLES {
        assert!(
            before
                .iter()
                .any(|row| row.starts_with(&format!("{table} "))),
            "{table} har inga rader"
        );
    }

    let server = Server::start_in(step6.data_dir, &[]);

    let data_dir = server.data_dir.path();
    assert_eq!(schema_version(&path).await, 4);
    let copies = file_names(&data_dir.join("kopior/org"));
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(
        copies[0].starts_with(&format!("{}.schema3.", step6.id)),
        "{copies:?}"
    );
    let copy = data_dir.join("kopior/org").join(&copies[0]);
    assert_eq!(schema_version(&copy).await, 3);
    assert_eq!(all_rows(&copy, &TABLES).await, before);
    assert_eq!(all_rows(&path, &TABLES).await, before);
    let new = [
        "leverantor",
        "leverantor_betalkonto",
        "leverantorforslag",
        "leverantorforslag_falt",
        "leverantorhandelse",
        "leverantorhandelse_falt",
    ];
    assert_eq!(all_rows(&path, &new).await, Vec::<String>::new());
}
