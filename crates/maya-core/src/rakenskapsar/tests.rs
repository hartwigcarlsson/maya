//! Räkenskapsår, stängning och händelser (krav Q3). Triggers och CHECK prövas med SQL direkt
//! mot företagets fil, utan resten av `maya-core`.

use sqlx::SqliteConnection;
use tempfile::{TempDir, tempdir};

use crate::{
    Database,
    auth::UserId,
    organisation::{self, Organisations},
};

/// Ett registrerat företag med en ny fil.
struct File {
    _dir: TempDir,
    conn: SqliteConnection,
}

impl File {
    async fn new() -> Self {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();
        let mut tx = db.begin_write().await.unwrap();
        sqlx::query(
            "INSERT INTO user_account (id, user_handle, email, name, created_at)
             VALUES (1, '00000000-0000-4000-8000-000000000001', 'a@example.se', 'Anna',
                     '2026-12-20T12:00:00Z')",
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let registered = Organisations::new(&db)
            .register(UserId(1), "556677-8899", "Exempel AB")
            .await
            .unwrap();
        let path = organisation::file_path(dir.path(), &registered.id);
        db.close().await;
        let conn = organisation::open_file(&path).await.unwrap();
        Self { _dir: dir, conn }
    }

    /// Kör satserna och svarar med felet, eller `Ok` om de gick igenom.
    async fn sql(&mut self, statement: &str) -> Result<(), String> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(statement.to_owned()))
            .execute(&mut self.conn)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn ok(&mut self, statement: &str) {
        if let Err(error) = self.sql(statement).await {
            panic!("{statement} nekades: {error}");
        }
    }

    /// Satsen nekas med ett fel som innehåller `reason`.
    async fn refused(&mut self, statement: &str, reason: &str) {
        match self.sql(statement).await {
            Ok(()) => panic!("{statement} gick igenom"),
            Err(error) => assert!(error.contains(reason), "{statement}: {error}"),
        }
    }

    async fn count(&mut self, table: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&mut self.conn)
            .await
            .unwrap()
    }

    /// Ett aktiebolag och ett första år, `2025-07-15 – 2026-06-30`.
    async fn with_first_year(mut self) -> Self {
        self.ok("INSERT INTO foretagsform (id, form, svar, kalenderar) VALUES (1, 'aktiebolag', NULL, 0)")
            .await;
        self.ok(&year("2025-07-15", "2026-06-30", 1)).await;
        self
    }
}

fn year(start: &str, slut: &str, forsta: i64) -> String {
    format!("INSERT INTO rakenskapsar (start, slut, forsta) VALUES ('{start}', '{slut}', {forsta})")
}

const CHECK: &str = "CHECK constraint failed";

/// Krav Y8, D21 och risk R2: följden, datumen och gränsen på arton månader.
#[tokio::test]
async fn sql_sequence() {
    let mut file = File::new().await.with_first_year().await;
    file.refused(&year("2026-07-02", "2027-06-30", 0), "starts the day after")
        .await;
    file.refused(&year("2026-06-30", "2027-06-30", 0), "starts the day after")
        .await;
    file.refused(&year("2026-07-01", "2027-06-30", 1), "only the first")
        .await;
    file.ok(&year("2026-07-01", "2027-06-30", 0)).await;
    assert_eq!(file.count("rakenskapsar").await, 2);

    // Varje datum prövas i en tom tabell, så att triggern för följden inte nås.
    let mut file = File::new().await;
    for start in [
        "skräp",
        "2026-02-31",
        "2026-1-01",
        "-2026-01-01",
        "20260101",
    ] {
        file.refused(&year(start, "2026-12-31", 1), CHECK).await;
    }
    for slut in ["skräp", "2026-02-31", "2026-1-31", "-2026-12-31"] {
        file.refused(&year("2026-01-01", slut, 1), "").await;
    }
    file.refused(&year("2026-07-01", "2026-06-30", 1), CHECK)
        .await;
    file.refused(&year("2025-07-15", "2027-01-31", 1), CHECK)
        .await;
    file.refused(&year("2025-07-01", "2027-01-31", 1), CHECK)
        .await;
    file.refused(&year("2026-07-01", "2027-06-29", 0), "last day of a month")
        .await;
    file.refused(
        "INSERT INTO rakenskapsar (start, slut, forsta, stangt_at)
         VALUES ('2026-01-01', '2026-12-31', 0, '2026-12-22T13:00:00Z')",
        "is open",
    )
    .await;
    assert_eq!(file.count("rakenskapsar").await, 0);

    for (start, slut) in [("2025-07-15", "2026-12-31"), ("2025-08-31", "2027-01-31")] {
        file.ok(&year(start, slut, 1)).await;
        file.ok("DELETE FROM rakenskapsar").await;
    }

    // En tidpunkt som inte är RFC 3339 i UTC.
    file.ok(&year("2026-01-01", "2026-12-31", 0)).await;
    for at in [
        "2026-12-22 13:00:00",
        "2026-12-22T13:00:00+01:00",
        "2026-12-22T13:00:00.5Z",
        "2026-12-22T25:00:00Z",
        "skräp",
    ] {
        file.refused(
            &format!("UPDATE rakenskapsar SET stangt_at = '{at}'"),
            CHECK,
        )
        .await;
    }
    file.ok("UPDATE rakenskapsar SET stangt_at = '2026-12-22T13:00:00Z'")
        .await;
}

/// Krav Y9, Y10, L1, L2, E6 och H2: det som inte får ändras.
#[tokio::test]
async fn sql_permanent() {
    let mut file = File::new().await.with_first_year().await;
    file.ok(&year("2026-07-01", "2027-06-30", 0)).await;
    for statement in [
        "UPDATE rakenskapsar SET start = '2025-07-01' WHERE start = '2025-07-15'",
        "UPDATE rakenskapsar SET slut = '2026-12-31' WHERE start = '2025-07-15'",
        "UPDATE rakenskapsar SET forsta = 0 WHERE start = '2025-07-15'",
        "UPDATE rakenskapsar SET slut = slut",
    ] {
        file.refused(statement, "never change").await;
    }

    // Stängning i ordning, en gång.
    file.refused(
        "UPDATE rakenskapsar SET stangt_at = '2027-07-01T10:00:00Z' WHERE start = '2026-07-01'",
        "after every earlier one",
    )
    .await;
    file.ok(
        "UPDATE rakenskapsar SET stangt_at = '2026-12-22T13:00:00Z' WHERE start = '2025-07-15'",
    )
    .await;
    file.refused(
        "UPDATE rakenskapsar SET stangt_at = '2026-12-23T13:00:00Z' WHERE start = '2025-07-15'",
        "stays closed",
    )
    .await;
    file.refused(
        "UPDATE rakenskapsar SET stangt_at = NULL WHERE start = '2025-07-15'",
        "stays closed",
    )
    .await;

    // Bara det senaste öppna året kan tas bort.
    file.refused(
        "DELETE FROM rakenskapsar WHERE start = '2025-07-15'",
        "only the latest open",
    )
    .await;
    file.ok(&year("2027-07-01", "2028-06-30", 0)).await;
    file.refused(
        "DELETE FROM rakenskapsar WHERE start = '2026-07-01'",
        "only the latest open",
    )
    .await;
    file.ok("DELETE FROM rakenskapsar WHERE start = '2027-07-01'")
        .await;
    assert_eq!(file.count("rakenskapsar").await, 2);

    // Företagsformen ändras inte så länge det finns ett år.
    file.refused(
        "UPDATE foretagsform SET form = 'stiftelse'",
        "does not change",
    )
    .await;
    file.refused("DELETE FROM foretagsform", "does not change")
        .await;
    file.refused(
        "INSERT INTO foretagsform (id, form, svar, kalenderar) VALUES (2, 'stiftelse', NULL, 0)",
        CHECK,
    )
    .await;
    file.refused(
        "INSERT INTO foretagsform (id, form, svar, kalenderar) VALUES (1, 'stiftelse', NULL, 0)",
        "UNIQUE",
    )
    .await;

    let mut empty = File::new().await;
    empty
        .ok("INSERT INTO foretagsform (id, form, svar, kalenderar) VALUES (1, 'aktiebolag', NULL, 0)")
        .await;
    empty
        .ok("UPDATE foretagsform SET form = 'handelsbolag', svar = 1, kalenderar = 1")
        .await;
    for statement in [
        "UPDATE foretagsform SET svar = NULL, kalenderar = 0",
        "UPDATE foretagsform SET form = 'aktiebolag'",
        "UPDATE foretagsform SET kalenderar = 0",
        "UPDATE foretagsform SET form = 'enskild_firma', svar = NULL, kalenderar = 0",
    ] {
        empty.refused(statement, CHECK).await;
    }
    empty.ok("DELETE FROM foretagsform").await;

    // Händelserna ändras och raderas aldrig.
    file.ok(
        "INSERT INTO handelse (kind, start, slut, forsta, at, user_id, user_name)
         VALUES ('skapat', '2025-07-15', '2026-06-30', 1, '2026-12-22T13:00:00Z', 1, 'Anna')",
    )
    .await;
    file.refused("UPDATE handelse SET user_name = 'Bertil'", "never change")
        .await;
    file.refused("DELETE FROM handelse", "never deleted").await;
    file.refused(
        "INSERT INTO handelse (kind, form, at, user_id, user_name)
         VALUES ('skapat', 'aktiebolag', '2026-12-22T13:00:00Z', 1, 'Anna')",
        CHECK,
    )
    .await;
    assert_eq!(file.count("handelse").await, 1);
}
