//! Kontoplanen (krav Q3). Triggers och CHECK prövas med SQL direkt mot företagets fil, utan
//! resten av `maya-core`.

use sqlx::SqliteConnection;
use tempfile::{TempDir, tempdir};

use crate::{
    Database,
    auth::UserId,
    organisation::{self, Organisations},
};

/// Ett registrerat företag med en ny fil.
pub(crate) struct File {
    _dir: TempDir,
    pub(crate) conn: SqliteConnection,
}

impl File {
    pub(crate) async fn new() -> Self {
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

    /// Ett företag med en kontoplan, kontogrupperna 19, 65 och 69 och kontot 1930.
    pub(crate) async fn with_kontoplan() -> Self {
        let mut file = Self::new().await;
        file.ok(
            "INSERT INTO kontoplan (id, kalla, urval_version, antal_konton, at, user_id, user_name)
             VALUES (1, 'Mayas kontoplan för aktiebolag, version 1, BAS 2026 v 1.1', 1, 1,
                     '2026-12-23T12:00:00Z', 1, 'Anna')",
        )
        .await;
        file.ok("INSERT INTO kontogrupp (nummer, namn)
             VALUES (19, 'Kassa och bank'), (65, 'Övriga externa tjänster'),
                    (69, 'Övriga externa kostnader')")
            .await;
        file.ok(
            "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
             VALUES (1930, 'Företagskonto', 1, 19, 1)",
        )
        .await;
        file
    }

    pub(crate) async fn ok(&mut self, statement: &str) {
        if let Err(error) = sqlx::raw_sql(sqlx::AssertSqlSafe(statement.to_owned()))
            .execute(&mut self.conn)
            .await
        {
            panic!("{statement}: {error}");
        }
    }

    /// Kör satsen och svarar med felet. Faller om satsen går igenom.
    pub(crate) async fn err(&mut self, statement: &str) -> String {
        match sqlx::raw_sql(sqlx::AssertSqlSafe(statement.to_owned()))
            .execute(&mut self.conn)
            .await
        {
            Ok(_) => panic!("gick igenom: {statement}"),
            Err(error) => error.to_string(),
        }
    }

    /// Kör satsen med ett namn och svarar med felet, eller `None` om den gick igenom.
    pub(crate) async fn with_name(&mut self, statement: &str, name: &str) -> Option<String> {
        sqlx::query(sqlx::AssertSqlSafe(statement.to_owned()))
            .bind(name)
            .execute(&mut self.conn)
            .await
            .err()
            .map(|error| error.to_string())
    }

    pub(crate) async fn scalar(&mut self, query: &str) -> String {
        sqlx::query_scalar(sqlx::AssertSqlSafe(query.to_owned()))
            .fetch_one(&mut self.conn)
            .await
            .unwrap()
    }
}

fn assert_check(error: &str) {
    assert!(error.contains("CHECK constraint failed"), "{error}");
}

/// Kontots nummer är fyra siffror, 1000–8999, och sparas som heltal (krav D26, J2).
#[tokio::test]
async fn sql_checks_konto_nummer() {
    let mut file = File::with_kontoplan().await;
    for nummer in ["999", "9000", "-1930", "19300"] {
        let error = file
            .err(&format!(
                "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
                 VALUES ({nummer}, 'Test', 1, 19, 0)"
            ))
            .await;
        assert_check(&error);
    }
    let error = file
        .err(
            "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
             VALUES ('19a0', 'Test', 1, 19, 0)",
        )
        .await;
    assert!(error.contains("datatype mismatch"), "{error}");
    for nummer in ["1000", "8999"] {
        file.ok(&format!(
            "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
             VALUES ({nummer}, 'Test', 1, 19, 0)"
        ))
        .await;
    }
    // En STRICT-tabell gör om texten till heltal i en kolumn med typen INTEGER.
    file.ok("DELETE FROM konto WHERE nummer = 1930").await;
    file.ok(
        "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
         VALUES ('1930', 'Företagskonto', 1, 19, 1)",
    )
    .await;
    assert_eq!(
        file.scalar("SELECT typeof(nummer) FROM konto WHERE nummer = 1930")
            .await,
        "integer"
    );
    for (column, value) in [("aktiv", "2"), ("fran_urvalet", "2")] {
        let statement = format!(
            "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
             VALUES (1940, 'Test', {}, 19, {})",
            if column == "aktiv" { value } else { "1" },
            if column == "fran_urvalet" { value } else { "0" },
        );
        assert_check(&file.err(&statement).await);
    }
}

/// Kontogruppens nummer är 10–89 (krav D26).
#[tokio::test]
async fn sql_checks_kontogrupp_nummer() {
    let mut file = File::new().await;
    for nummer in ["9", "90", "0"] {
        let error = file
            .err(&format!(
                "INSERT INTO kontogrupp (nummer, namn) VALUES ({nummer}, 'Test')"
            ))
            .await;
        assert_check(&error);
    }
    file.ok("INSERT INTO kontogrupp (nummer, namn) VALUES (10, 'Test'), (89, 'Test')")
        .await;
}

/// Namnen har 1–200 tecken utan blanksteg runt om, radbrytningar och styrtecken, räknat i
/// tecken (krav J3). Gäller konto, kontogrupp, händelserna och ändringarna i förslag.
#[tokio::test]
async fn sql_checks_namn() {
    let mut file = File::with_kontoplan().await;
    file.ok(
        "INSERT INTO forslag (id, motivering, status, at, user_id, user_name, grant_id, client_id,
                              client_name)
         VALUES (1, 'Motivering', 'vantar', '2026-12-23T12:00:00Z', 1, 'Anna', 1,
                 'cHYwIVcBPm_MGL00w8hgr', 'Claude Code')",
    )
    .await;
    let statements = [
        "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet) VALUES (6994, ?, 1, 69, 0)",
        "INSERT INTO kontogrupp (nummer, namn) VALUES (62, ?)",
        "INSERT INTO kontohandelse (typ, nummer, namn_efter, kontogrupp, fran_urvalet, aktiv, at,
                                    user_id, user_name)
         VALUES ('tillagt', 6994, ?, 69, 0, 1, '2026-12-23T12:00:00Z', 1, 'Anna')",
        "INSERT INTO kontohandelse (typ, nummer, namn_fore, namn_efter, at, user_id, user_name)
         VALUES ('namn_andrat', 6994, ?, 'Test', '2026-12-23T12:00:00Z', 1, 'Anna')",
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer, namn)
         VALUES (1, 1, 'lagg_till', 6994, ?)",
    ];
    let long_ok = "å".repeat(100) + &"ä".repeat(99) + "ö";
    assert_eq!(long_ok.chars().count(), 200);
    let too_long = "ö".repeat(201);
    let bad = [
        String::new(),
        too_long,
        "Två\nrader".to_owned(),
        "Med\rretur".to_owned(),
        "Med\ttabb".to_owned(),
        "Med\u{1}styrtecken".to_owned(),
        "Med\u{7f}delete".to_owned(),
        "Med\u{85}nästa rad".to_owned(),
        "Med\u{2028}radskiljare".to_owned(),
        " Blanksteg först".to_owned(),
        "Blanksteg sist ".to_owned(),
    ];
    for statement in statements {
        for name in &bad {
            let error = file
                .with_name(statement, name)
                .await
                .unwrap_or_else(|| panic!("{name:?} gick igenom: {statement}"));
            assert_check(&error);
        }
        assert_eq!(
            file.with_name(statement, &long_ok).await,
            None,
            "{statement}"
        );
        // Raden tas bort igen där det går, så att nästa sats kan använda samma nummer.
        let _ = sqlx::raw_sql(
            "DELETE FROM konto WHERE nummer = 6994; DELETE FROM kontogrupp WHERE nummer = 62",
        )
        .execute(&mut file.conn)
        .await;
    }
    let length = file
        .scalar("SELECT CAST(length(namn) AS TEXT) FROM forslag_andring WHERE nummer = 6994")
        .await;
    assert_eq!(length, "200");
}

/// Tidpunkter är RFC 3339 i UTC, som 2026-12-23T12:00:00Z (krav D21 i spec 005).
#[tokio::test]
async fn sql_checks_tidpunkt() {
    let mut file = File::new().await;
    for at in [
        "2026-12-23",
        "2026-12-23 12:00:00",
        "2026-12-23T12:00:00+01:00",
        "2026-12-23T12:00:00.000Z",
        "2026-13-23T12:00:00Z",
        "skräp",
    ] {
        let error = file
            .err(&format!(
                "INSERT INTO kontoplan (id, kalla, urval_version, antal_konton, at, user_id, user_name)
                 VALUES (1, 'Källa', 1, 130, '{at}', 1, 'Anna')"
            ))
            .await;
        assert_check(&error);
        let error = file
            .err(&format!(
                "INSERT INTO kontohandelse (typ, at, user_id, user_name)
                 VALUES ('kontoplan_skapad', '{at}', 1, 'Anna')"
            ))
            .await;
        assert_check(&error);
        let error = file
            .err(&format!(
                "INSERT INTO forslag (motivering, status, at, user_id, user_name, grant_id,
                                      client_id, client_name)
                 VALUES ('M', 'vantar', '{at}', 1, 'Anna', 1, 'cHYwIVcBPm_MGL00w8hgr', NULL)"
            ))
            .await;
        assert_check(&error);
    }
    file.ok(
        "INSERT INTO kontoplan (id, kalla, urval_version, antal_konton, at, user_id, user_name)
         VALUES (1, 'Källa', 1, 130, '2026-12-23T12:00:00Z', 1, 'Anna')",
    )
    .await;
}

/// Ett konto hör till en kontogrupp som finns (krav D27).
#[tokio::test]
async fn sql_checks_foreign_key() {
    let mut file = File::with_kontoplan().await;
    let error = file
        .err(
            "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
             VALUES (6212, 'Mobiltelefon', 1, 62, 0)",
        )
        .await;
    assert!(error.contains("FOREIGN KEY constraint failed"), "{error}");
}

/// Kontoplanen har en rad, som aldrig ändras eller raderas, och kontogrupperna ändras inte
/// (krav U12, D28).
#[tokio::test]
async fn sql_permanent_kontoplan() {
    let mut file = File::with_kontoplan().await;
    for statement in [
        "INSERT INTO kontoplan (id, kalla, urval_version, antal_konton, at, user_id, user_name)
         VALUES (1, 'Källa', 1, 130, '2026-12-23T12:00:00Z', 1, 'Anna')",
        "INSERT INTO kontoplan (kalla, urval_version, antal_konton, at, user_id, user_name)
         VALUES ('Källa', 1, 130, '2026-12-23T12:00:00Z', 1, 'Anna')",
    ] {
        let error = file.err(statement).await;
        assert!(error.contains("kontoplan has one row"), "{error}");
    }
    for statement in [
        "UPDATE kontoplan SET antal_konton = 131",
        "UPDATE kontoplan SET kalla = kalla",
    ] {
        let error = file.err(statement).await;
        assert!(error.contains("kontoplan never changes"), "{error}");
    }
    let error = file.err("DELETE FROM kontoplan").await;
    assert!(error.contains("kontoplan is never deleted"), "{error}");
    for statement in [
        "UPDATE kontogrupp SET namn = 'Bank' WHERE nummer = 19",
        "UPDATE kontogrupp SET nummer = 18 WHERE nummer = 19",
    ] {
        let error = file.err(statement).await;
        assert!(error.contains("kontogrupp never changes"), "{error}");
    }
    let error = file.err("DELETE FROM kontogrupp WHERE nummer = 65").await;
    assert!(error.contains("kontogrupp is never deleted"), "{error}");
    assert_eq!(file.scalar("SELECT kalla FROM kontoplan").await.len(), 58);
}

/// Nummer, grupp och ursprung ändras aldrig, men namn och läge gör det, och ett konto kan tas
/// bort (krav J5, J6, J7).
#[tokio::test]
async fn sql_permanent_konto() {
    let mut file = File::with_kontoplan().await;
    for statement in [
        "UPDATE konto SET nummer = 1931 WHERE nummer = 1930",
        "UPDATE konto SET kontogrupp = 65 WHERE nummer = 1930",
        "UPDATE konto SET fran_urvalet = 0 WHERE nummer = 1930",
    ] {
        let error = file.err(statement).await;
        assert!(
            error.contains("konto.nummer, kontogrupp and fran_urvalet never change"),
            "{error}"
        );
    }
    file.ok("UPDATE konto SET namn = 'Bankkonto', aktiv = 0 WHERE nummer = 1930")
        .await;
    assert_eq!(
        file.scalar("SELECT namn || ' ' || aktiv FROM konto").await,
        "Bankkonto 0"
    );
    file.ok("DELETE FROM konto WHERE nummer = 1930").await;
    assert_eq!(
        file.scalar("SELECT CAST(count(*) AS TEXT) FROM konto")
            .await,
        "0"
    );
}

/// Händelserna ändras och raderas aldrig, och pekar inte på ett konto som måste finnas
/// (krav H5, D27).
#[tokio::test]
async fn sql_permanent_kontohandelse() {
    let mut file = File::with_kontoplan().await;
    file.ok(
        "INSERT INTO kontohandelse (typ, at, user_id, user_name)
         VALUES ('kontoplan_skapad', '2026-12-23T12:00:00Z', 1, 'Anna');
         INSERT INTO kontohandelse (typ, nummer, namn_efter, kontogrupp, fran_urvalet, aktiv, at,
                                    user_id, user_name)
         VALUES ('fran_urvalet', 1930, 'Företagskonto', 19, 1, 1, '2026-12-23T12:00:00Z', 1, 'Anna');
         INSERT INTO kontohandelse (typ, nummer, namn_fore, kontogrupp, fran_urvalet, aktiv, at,
                                    user_id, user_name)
         VALUES ('borttaget', 6994, 'Testkonto', 69, 0, 1, '2026-12-23T12:00:00Z', 1, 'Anna');",
    )
    .await;
    for statement in [
        "UPDATE kontohandelse SET user_name = 'Bertil'",
        "UPDATE kontohandelse SET namn_efter = 'Bank' WHERE nummer = 1930",
    ] {
        let error = file.err(statement).await;
        assert!(error.contains("kontohandelse rows never change"), "{error}");
    }
    for statement in [
        "DELETE FROM kontohandelse",
        "DELETE FROM kontohandelse WHERE nummer = 6994",
    ] {
        let error = file.err(statement).await;
        assert!(
            error.contains("kontohandelse rows are never deleted"),
            "{error}"
        );
    }
    assert_eq!(
        file.scalar("SELECT CAST(count(*) AS TEXT) FROM kontohandelse")
            .await,
        "3"
    );
}

/// Varje typ av händelse har de kolumner som H4 räknar upp, och inga andra.
#[tokio::test]
async fn sql_checks_kontohandelse_typ() {
    let mut file = File::with_kontoplan().await;
    file.ok(
        "INSERT INTO forslag (id, motivering, status, at, user_id, user_name, grant_id, client_id,
                              client_name)
         VALUES (1, 'Motivering', 'vantar', '2026-12-23T12:00:00Z', 1, 'Anna', 1,
                 'cHYwIVcBPm_MGL00w8hgr', 'Claude Code')",
    )
    .await;
    let insert = |columns: &str, values: &str| {
        format!(
            "INSERT INTO kontohandelse (typ, {columns}, at, user_id, user_name)
             VALUES ({values}, '2026-12-23T12:00:00Z', 1, 'Anna')"
        )
    };
    let good = [
        insert("nummer", "'kontoplan_skapad', NULL"),
        insert(
            "nummer, namn_efter, kontogrupp, fran_urvalet, aktiv",
            "'fran_urvalet', 1930, 'Företagskonto', 19, 1, 1",
        ),
        insert(
            "nummer, namn_efter, kontogrupp, fran_urvalet, aktiv, forslag_id",
            "'tillagt', 6995, 'Molntjänster', 69, 0, 1, 1",
        ),
        insert(
            "nummer, namn_fore, namn_efter",
            "'namn_andrat', 1930, 'Företagskonto', 'Bank'",
        ),
        insert("nummer", "'inaktiverat', 1930"),
        insert("nummer, forslag_id", "'aktiverat', 1930, 1"),
        insert(
            "nummer, namn_fore, kontogrupp, fran_urvalet, aktiv",
            "'borttaget', 1930, 'Bank', 19, 1, 0",
        ),
        insert("forslag_id", "'forslag_skapat', 1"),
        insert("forslag_id", "'forslag_godkant', 1"),
        insert("forslag_id", "'forslag_avvisat', 1"),
        insert("forslag_id", "'forslag_angrat', 1"),
    ];
    for statement in &good {
        file.ok(statement).await;
    }
    let bad = [
        insert("nummer", "'okand', 1930"),
        insert("nummer", "'kontoplan_skapad', 1930"),
        insert("forslag_id", "'kontoplan_skapad', 1"),
        insert(
            "nummer, namn_efter, kontogrupp, aktiv",
            "'fran_urvalet', 1930, 'F', 19, 1",
        ),
        insert(
            "nummer, namn_efter, kontogrupp, fran_urvalet, aktiv, forslag_id",
            "'fran_urvalet', 1930, 'F', 19, 1, 1, 1",
        ),
        insert(
            "nummer, namn_efter, fran_urvalet, aktiv",
            "'tillagt', 6995, 'M', 0, 1",
        ),
        insert("nummer, namn_efter", "'namn_andrat', 1930, 'Bank'"),
        insert("nummer, namn_fore", "'namn_andrat', 1930, 'Bank'"),
        insert(
            "nummer, namn_fore, namn_efter",
            "'inaktiverat', 1930, 'Bank', 'Bank'",
        ),
        insert("namn_fore", "'aktiverat', 'Bank'"),
        insert(
            "nummer, namn_fore, kontogrupp, fran_urvalet",
            "'borttaget', 1930, 'Bank', 19, 1",
        ),
        insert("nummer", "'forslag_skapat', 1930"),
        insert("nummer, forslag_id", "'forslag_godkant', 1930, 1"),
        insert("namn_efter", "'forslag_avvisat', 'Bank'"),
    ];
    for statement in &bad {
        assert_check(&file.err(statement).await);
    }
    // Ett förslag som inte finns.
    let error = file.err(&insert("forslag_id", "'forslag_angrat', 2")).await;
    assert!(error.contains("FOREIGN KEY constraint failed"), "{error}");
}
