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

// Genom `maya-core` (krav Q3).

use std::collections::BTreeMap;

use super::{
    Andrat, Error, Filter, HandelseTyp, Klass, Konto, Kontoplan, NamnError, NummerError, NyttKonto,
    NyttKontoErrors, urval,
};
use crate::{auth::Clock, organisation::OrganisationId};

/// Två användare och ett företag utan företagsform och räkenskapsår, som användare 1
/// registrerade.
pub(crate) struct Setup {
    pub(crate) dir: TempDir,
    pub(crate) db: Database,
    pub(crate) id: OrganisationId,
}

pub(crate) const ANNA: UserId = UserId(1);
pub(crate) const BERTIL: UserId = UserId(2);

impl Setup {
    pub(crate) async fn new() -> Self {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();
        for (user, name) in [(1, "Anna Andersson"), (2, "Bertil Berg")] {
            let mut tx = db.begin_write().await.unwrap();
            sqlx::query(
                "INSERT INTO user_account (id, user_handle, email, name, created_at)
                 VALUES (?, ?, ?, ?, '2026-12-20T12:00:00Z')",
            )
            .bind(user)
            .bind(format!("00000000-0000-4000-8000-00000000000{user}"))
            .bind(format!("user{user}@example.se"))
            .bind(name)
            .execute(&mut *tx)
            .await
            .unwrap();
            tx.commit().await.unwrap();
        }
        let id = Organisations::new(&db)
            .register(ANNA, "556677-8899", "Exempel AB")
            .await
            .unwrap()
            .id;
        Self { dir, db, id }
    }

    /// Med klockan på 2026-12-23 kl. 13.00 svensk tid.
    pub(crate) fn kontoplan(&self) -> Kontoplan {
        Kontoplan::new(
            &self.db,
            Clock::frozen_at("2026-12-23T12:00:00Z".parse().unwrap()),
        )
    }

    /// Med en kontoplan som Anna har skapat.
    pub(crate) async fn created() -> Self {
        let setup = Self::new().await;
        setup.kontoplan().create(ANNA, &setup.id).await.unwrap();
        setup
    }

    pub(crate) fn path(&self) -> std::path::PathBuf {
        organisation::file_path(self.dir.path(), &self.id)
    }

    pub(crate) async fn rows(&self, query: &str) -> Vec<String> {
        let mut conn = organisation::open_file(&self.path()).await.unwrap();
        let rows = sqlx::query_scalar(sqlx::AssertSqlSafe(query.to_owned()))
            .fetch_all(&mut conn)
            .await
            .unwrap();
        sqlx::Connection::close(conn).await.unwrap();
        rows
    }

    pub(crate) async fn count(&self, table: &str) -> i64 {
        self.rows(&format!("SELECT CAST(count(*) AS TEXT) FROM {table}"))
            .await[0]
            .parse()
            .unwrap()
    }

    /// Händelserna efter `after` som text, i ordning.
    pub(crate) async fn events_after(&self, after: i64) -> Vec<String> {
        self.rows(&format!(
            "SELECT typ || ' ' || coalesce(nummer, '-') || ' ' || coalesce(namn_fore, '-') || ' '
                    || coalesce(namn_efter, '-') || ' ' || coalesce(kontogrupp, '-') || ' '
                    || coalesce(fran_urvalet, '-') || ' ' || coalesce(aktiv, '-') || ' '
                    || coalesce(forslag_id, '-') || ' ' || at || ' ' || user_id || ' '
                    || user_name
             FROM kontohandelse WHERE id > {after} ORDER BY id"
        ))
        .await
    }

    pub(crate) async fn last_event(&self) -> i64 {
        self.rows("SELECT CAST(coalesce(max(id), 0) AS TEXT) FROM kontohandelse")
            .await[0]
            .parse()
            .unwrap()
    }

    pub(crate) async fn konton(&self, filter: &Filter) -> Vec<u16> {
        self.kontoplan()
            .read(ANNA, &self.id, filter)
            .await
            .unwrap()
            .kontoplan
            .unwrap()
            .konton
            .iter()
            .map(|konto| konto.nummer)
            .collect()
    }
}

fn nytt(nummer: &str, namn: &str) -> NyttKonto {
    NyttKonto {
        nummer: nummer.to_owned(),
        namn: namn.to_owned(),
    }
}

fn fields(result: Result<Konto, Error>) -> NyttKontoErrors {
    match result {
        Err(Error::Fields(errors)) => errors,
        other => panic!("väntade fel i fälten: {other:?}"),
    }
}

const AT: &str = "2026-12-23T12:00:00Z";

/// Krav U1, U10, U11, U15 och H4: kontoplanen skapas från urvalet.
#[tokio::test]
async fn create() {
    let setup = Setup::new().await;
    let created = setup.kontoplan().create(ANNA, &setup.id).await.unwrap();
    assert_eq!(created.antal_konton, 130);

    // Företaget har varken företagsform eller räkenskapsår.
    assert_eq!(setup.count("foretagsform").await, 0);
    assert_eq!(setup.count("rakenskapsar").await, 0);
    assert_eq!(
        setup
            .rows(
                "SELECT kalla || ' | ' || urval_version || ' | ' || antal_konton || ' | ' || at
                        || ' | ' || user_id || ' | ' || user_name FROM kontoplan"
            )
            .await,
        [format!(
            "Mayas kontoplan för aktiebolag, version 1, BAS 2026 v 1.1 | 1 | 130 | {AT} | 1 | \
             Anna Andersson"
        )]
    );
    assert_eq!(setup.count("kontogrupp").await, 70);
    assert_eq!(
        setup
            .rows("SELECT CAST(count(DISTINCT kontogrupp) AS TEXT) FROM konto")
            .await,
        ["44"]
    );
    assert_eq!(
        setup
            .rows("SELECT CAST(count(*) AS TEXT) FROM konto WHERE aktiv = 1 AND fran_urvalet = 1")
            .await,
        ["130"]
    );
    let urval = urval::urval();
    let konton: Vec<String> = urval
        .konton
        .iter()
        .map(|konto| format!("{} {} {}", konto.nummer, konto.namn, konto.kontogrupp))
        .collect();
    assert_eq!(
        setup
            .rows("SELECT nummer || ' ' || namn || ' ' || kontogrupp FROM konto ORDER BY nummer")
            .await,
        konton
    );
    let grupper: Vec<String> = urval
        .kontogrupper
        .iter()
        .map(|grupp| format!("{} {}", grupp.nummer, grupp.namn))
        .collect();
    assert_eq!(
        setup
            .rows("SELECT nummer || ' ' || namn FROM kontogrupp ORDER BY nummer")
            .await,
        grupper
    );

    // En händelse för kontoplanen och en per konto, i nummerordning.
    let mut events = vec![format!(
        "kontoplan_skapad - - - - - - - {AT} 1 Anna Andersson"
    )];
    events.extend(urval.konton.iter().map(|konto| {
        format!(
            "fran_urvalet {} - {} {} 1 1 - {AT} 1 Anna Andersson",
            konto.nummer, konto.namn, konto.kontogrupp
        )
    }));
    assert_eq!(setup.events_after(0).await, events);

    // Ett andra försök ändrar inget.
    assert!(matches!(
        setup.kontoplan().create(ANNA, &setup.id).await,
        Err(Error::AlreadyExists)
    ));
    assert_eq!(setup.count("kontoplan").await, 1);
    assert_eq!(setup.count("konto").await, 130);
    assert_eq!(setup.count("kontogrupp").await, 70);
    assert_eq!(setup.count("kontohandelse").await, 131);
}

/// Krav U12: tio samtidiga försök ger en kontoplan.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn create_concurrently() {
    let setup = Setup::new().await;
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..10 {
        let kontoplan = setup.kontoplan();
        let id = setup.id.clone();
        tasks.spawn(async move { kontoplan.create(ANNA, &id).await });
    }
    let (mut created, mut exists) = (0, 0);
    while let Some(result) = tasks.join_next().await {
        match result.unwrap() {
            Ok(_) => created += 1,
            Err(Error::AlreadyExists) => exists += 1,
            Err(error) => panic!("{error}"),
        }
    }
    assert_eq!((created, exists), (1, 9));
    assert_eq!(setup.count("kontoplan").await, 1);
    assert_eq!(setup.count("konto").await, 130);
    assert_eq!(setup.count("kontohandelse").await, 131);
}

/// Krav J1–J4: ett eget konto läggs till.
#[tokio::test]
async fn add() {
    let setup = Setup::created().await;
    let k = setup.kontoplan();
    let id = &setup.id;
    let before = setup.last_event().await;

    let konto = k.add(ANNA, id, &nytt("6994", "Testkonto")).await.unwrap();
    assert_eq!(
        konto,
        Konto {
            nummer: 6994,
            namn: "Testkonto".to_owned(),
            aktiv: true,
            kontogrupp: 69,
            fran_urvalet: false,
            bas_namn: None,
        }
    );
    assert_eq!(
        setup.events_after(before).await,
        [format!(
            "tillagt 6994 - Testkonto 69 0 1 - {AT} 1 Anna Andersson"
        )]
    );

    // Gruppen med det högsta numret som inte är större än de två första siffrorna (J4).
    for (nummer, grupp) in [("4100", 40), ("6600", 65), ("7100", 70), ("8500", 84)] {
        let konto = k.add(ANNA, id, &nytt(nummer, "Test")).await.unwrap();
        assert_eq!(konto.kontogrupp, grupp, "{nummer}");
    }
    // Blanksteg runt numret och namnet tas bort.
    let konto = k
        .add(ANNA, id, &nytt(" 6996 ", "  Med blanksteg  "))
        .await
        .unwrap();
    assert_eq!((konto.nummer, konto.namn.as_str()), (6996, "Med blanksteg"));
    let longest = "åäö".repeat(66) + "åä";
    assert_eq!(longest.chars().count(), 200);
    let konto = k.add(ANNA, id, &nytt("6997", &longest)).await.unwrap();
    assert_eq!(konto.namn, longest);
    let after_good = setup.last_event().await;

    // Numret.
    assert_eq!(
        fields(k.add(ANNA, id, &nytt("", "Test")).await).nummer,
        Some(NummerError::Missing)
    );
    assert_eq!(
        fields(k.add(ANNA, id, &nytt("   ", "Test")).await).nummer,
        Some(NummerError::Missing)
    );
    for nummer in ["999", "9000", "12a", "19300", "0930", "-193", "1930.0"] {
        assert_eq!(
            fields(k.add(ANNA, id, &nytt(nummer, "Test")).await).nummer,
            Some(NummerError::Format),
            "{nummer}"
        );
    }
    assert_eq!(
        fields(k.add(ANNA, id, &nytt("1930", "Bank")).await),
        NyttKontoErrors {
            nummer: Some(NummerError::Exists {
                namn: "Företagskonto".to_owned()
            }),
            namn: None,
        }
    );
    k.change(ANNA, id, 1940, "Övriga bankkonton", false)
        .await
        .unwrap();
    let after_change = setup.last_event().await;
    assert_eq!(
        fields(k.add(ANNA, id, &nytt("1940", "Bank")).await).nummer,
        Some(NummerError::ExistsInactive {
            namn: "Övriga bankkonton".to_owned()
        })
    );

    // Namnet.
    for namn in ["", "   "] {
        assert_eq!(
            fields(k.add(ANNA, id, &nytt("6998", namn)).await).namn,
            Some(NamnError::Missing)
        );
    }
    assert_eq!(
        fields(k.add(ANNA, id, &nytt("6998", &"a".repeat(201))).await).namn,
        Some(NamnError::TooLong)
    );
    for namn in [
        "Två\nrader",
        "Med\ttabb",
        "Med\u{7}",
        "Med\u{85}nel",
        "Rad\u{2028}skiljare",
    ] {
        assert_eq!(
            fields(k.add(ANNA, id, &nytt("6998", namn)).await).namn,
            Some(NamnError::Styrtecken),
            "{namn:?}"
        );
    }
    // Båda felen på en gång.
    assert_eq!(
        fields(k.add(ANNA, id, &nytt("", "")).await),
        NyttKontoErrors {
            nummer: Some(NummerError::Missing),
            namn: Some(NamnError::Missing),
        }
    );
    assert_eq!(
        fields(k.add(ANNA, id, &nytt("1930", "")).await),
        NyttKontoErrors {
            nummer: Some(NummerError::Exists {
                namn: "Företagskonto".to_owned()
            }),
            namn: Some(NamnError::Missing),
        }
    );

    // Inget nekat försök gav en händelse eller ett konto.
    assert_eq!(after_change, after_good + 1);
    assert_eq!(setup.last_event().await, after_change);
    assert_eq!(setup.count("konto").await, 130 + 7);
    // Utan kontoplan.
    let empty = Setup::new().await;
    assert!(matches!(
        empty
            .kontoplan()
            .add(ANNA, &empty.id, &nytt("6994", "Test"))
            .await,
        Err(Error::NoKontoplan)
    ));
}

/// Krav J5, J6, J9 och H4: namn och läge ändras.
#[tokio::test]
async fn change() {
    let setup = Setup::created().await;
    let k = setup.kontoplan();
    let id = &setup.id;
    let before = setup.last_event().await;

    // Ett konto från urvalet byter namn och behåller nummer, grupp och ursprung.
    let andrat = k.change(ANNA, id, 1930, " Bankkonto ", true).await.unwrap();
    let Andrat::Changed {
        konto,
        namn_fore,
        aktiv_andrat,
    } = andrat
    else {
        panic!("{andrat:?}")
    };
    assert_eq!(namn_fore.as_deref(), Some("Företagskonto"));
    assert!(!aktiv_andrat);
    assert_eq!(
        konto,
        Konto {
            nummer: 1930,
            namn: "Bankkonto".to_owned(),
            aktiv: true,
            kontogrupp: 19,
            fran_urvalet: true,
            bas_namn: Some("Företagskonto".to_owned()),
        }
    );
    assert_eq!(
        setup
            .rows("SELECT nummer || ' ' || namn || ' ' || aktiv || ' ' || kontogrupp || ' ' || fran_urvalet FROM konto WHERE nummer = 1930")
            .await,
        ["1930 Bankkonto 1 19 1"]
    );

    // Namn och läge på en gång ger två händelser, och sedan aktiveras kontot igen.
    let andrat = k
        .change(ANNA, id, 6590, "Andra tjänster", false)
        .await
        .unwrap();
    assert!(matches!(
        andrat,
        Andrat::Changed {
            namn_fore: Some(_),
            aktiv_andrat: true,
            ..
        }
    ));
    let andrat = k
        .change(ANNA, id, 6590, "Andra tjänster", true)
        .await
        .unwrap();
    assert!(matches!(
        andrat,
        Andrat::Changed {
            namn_fore: None,
            aktiv_andrat: true,
            ..
        }
    ));
    assert_eq!(
        setup.events_after(before).await,
        [
            format!("namn_andrat 1930 Företagskonto Bankkonto - - - - {AT} 1 Anna Andersson"),
            format!(
                "namn_andrat 6590 Övriga externa tjänster Andra tjänster - - - - {AT} 1 \
                 Anna Andersson"
            ),
            format!("inaktiverat 6590 - - - - - - {AT} 1 Anna Andersson"),
            format!("aktiverat 6590 - - - - - - {AT} 1 Anna Andersson"),
        ]
    );
    let after = setup.last_event().await;

    // Samma namn och läge ger ingen händelse.
    let andrat = k.change(ANNA, id, 1930, "Bankkonto", true).await.unwrap();
    assert!(matches!(andrat, Andrat::Unchanged(ref konto) if konto.namn == "Bankkonto"));
    // Ett namn som inte går.
    for (namn, error) in [
        ("", NamnError::Missing),
        ("Två\nrader", NamnError::Styrtecken),
    ] {
        assert!(matches!(
            k.change(ANNA, id, 1930, namn, false).await,
            Err(Error::Namn(e)) if e == error
        ));
    }
    let long = "a".repeat(201);
    assert!(matches!(
        k.change(ANNA, id, 1930, &long, true).await,
        Err(Error::Namn(NamnError::TooLong))
    ));
    // Ett konto som har tagits bort.
    k.remove(ANNA, id, 6992).await.unwrap();
    let after_remove = setup.last_event().await;
    assert!(matches!(
        k.change(ANNA, id, 6992, "Kostnader", true).await,
        Err(Error::Gone)
    ));
    assert_eq!(after_remove, after + 1);
    assert_eq!(setup.last_event().await, after_remove);
    assert_eq!(
        setup
            .rows("SELECT namn || ' ' || aktiv FROM konto WHERE nummer = 1930")
            .await,
        ["Bankkonto 1"]
    );
}

/// Krav J7 och H4: ett konto tas bort och läggs till igen.
#[tokio::test]
async fn remove() {
    let setup = Setup::created().await;
    let k = setup.kontoplan();
    let id = &setup.id;
    k.add(ANNA, id, &nytt("6994", "Testkonto")).await.unwrap();
    k.change(ANNA, id, 1940, "Övriga bankkonton", false)
        .await
        .unwrap();
    let before = setup.last_event().await;

    let konto = k.remove(ANNA, id, 6994).await.unwrap();
    assert_eq!((konto.nummer, konto.fran_urvalet), (6994, false));
    let konto = k.remove(ANNA, id, 1940).await.unwrap();
    assert_eq!(
        (konto.nummer, konto.fran_urvalet, konto.aktiv),
        (1940, true, false)
    );
    assert_eq!(
        setup.events_after(before).await,
        [
            format!("borttaget 6994 Testkonto - 69 0 1 - {AT} 1 Anna Andersson"),
            format!("borttaget 1940 Övriga bankkonton - 19 1 0 - {AT} 1 Anna Andersson"),
        ]
    );
    assert!(
        setup
            .rows("SELECT CAST(nummer AS TEXT) FROM konto WHERE nummer IN (1940, 6994)")
            .await
            .is_empty()
    );

    // Ett borttaget nummer går att lägga till igen och blir då eget.
    let konto = k.add(ANNA, id, &nytt("1940", "Sparkonto")).await.unwrap();
    assert_eq!(
        (
            konto.kontogrupp,
            konto.fran_urvalet,
            konto.aktiv,
            konto.bas_namn
        ),
        (19, false, true, None)
    );
    let after = setup.last_event().await;
    assert!(matches!(k.remove(ANNA, id, 1234).await, Err(Error::Gone)));
    assert!(matches!(k.remove(ANNA, id, 6994).await, Err(Error::Gone)));
    assert_eq!(setup.last_event().await, after);
}

/// Krav S33, W73 och M19: flikar, sökning och inaktiva.
#[tokio::test]
async fn filter() {
    let setup = Setup::created().await;
    let filter = |klass: &str, sok: &str, inaktiva: bool| Filter {
        klass: Klass::parse(klass),
        sok: sok.to_owned(),
        inaktiva,
    };
    let urval = urval::urval();
    let in_klass = |klasser: &[u16]| -> Vec<u16> {
        urval
            .konton
            .iter()
            .map(|konto| konto.nummer)
            .filter(|nummer| klasser.contains(&(nummer / 1000)))
            .collect()
    };

    assert_eq!(Klass::parse(""), Klass::Alla);
    assert_eq!(Klass::parse("1"), Klass::En(1));
    assert_eq!(Klass::parse("8"), Klass::En(8));
    assert_eq!(Klass::parse("5-6"), Klass::FemSex);
    for wrong in ["0", "9", "x", "5–6", "1-2", " 1", "10"] {
        assert_eq!(Klass::parse(wrong), Klass::Alla, "{wrong:?}");
    }

    let klass_1 = setup.konton(&filter("1", "", false)).await;
    assert_eq!(klass_1, in_klass(&[1]));
    assert_eq!((klass_1[0], *klass_1.last().unwrap()), (1220, 1940));
    assert_eq!(
        setup.konton(&filter("5-6", "", false)).await,
        in_klass(&[5, 6])
    );
    assert_eq!(setup.konton(&filter("", "", false)).await.len(), 130);
    assert_eq!(setup.konton(&filter("", "1930", false)).await, [1930]);
    assert_eq!(
        setup.konton(&filter("", "19", false)).await,
        [1910, 1920, 1930, 1940]
    );
    for sok in ["övriga externa", "ÖVRIGA EXTERNA", " Övriga Externa "] {
        assert_eq!(
            setup.konton(&filter("", sok, false)).await,
            [6590, 6990, 6991, 6992],
            "{sok:?}"
        );
    }
    assert_eq!(
        setup.konton(&filter("", "övriga", false)).await,
        [1790, 1940, 2990, 3990, 6590, 6990, 6991, 6992, 7690]
    );
    assert!(
        setup
            .konton(&filter("1", "övriga externa", false))
            .await
            .is_empty()
    );

    // Inaktiva visas bara med `inaktiva`.
    let k = setup.kontoplan();
    k.change(ANNA, &setup.id, 1940, "Övriga bankkonton", false)
        .await
        .unwrap();
    assert_eq!(
        setup.konton(&filter("1", "19", false)).await,
        [1910, 1920, 1930]
    );
    assert_eq!(
        setup.konton(&filter("1", "19", true)).await,
        [1910, 1920, 1930, 1940]
    );

    // Antalen per klass följer sok och inaktiva och summerar till antalet i Alla.
    let read = |filter: Filter| {
        let k = k.clone();
        let id = setup.id.clone();
        async move { k.read(ANNA, &id, &filter).await.unwrap().kontoplan.unwrap() }
    };
    let alla = read(filter("1", "", false)).await;
    assert_eq!(alla.antal.alla(), 129);
    assert_eq!(alla.antal.klass(Klass::Alla), 129);
    assert_eq!(alla.antal.klass(Klass::En(1)), in_klass(&[1]).len() - 1);
    assert_eq!(alla.antal.klass(Klass::FemSex), in_klass(&[5, 6]).len());
    assert_eq!((alla.totalt, alla.inaktiva), (130, 1));
    let med_inaktiva = read(filter("", "", true)).await;
    assert_eq!(med_inaktiva.antal.alla(), 130);
    assert_eq!(med_inaktiva.konton.len(), 130);
    let ovriga = read(filter("5-6", "övriga", false)).await;
    assert_eq!(ovriga.konton.len(), 4);
    assert_eq!(ovriga.antal.per_klass, [1, 1, 1, 0, 0, 4, 1, 0]);
    assert_eq!(ovriga.antal.alla(), 8);
    let ovriga = read(filter("5-6", "övriga", true)).await;
    assert_eq!(ovriga.antal.per_klass, [2, 1, 1, 0, 0, 4, 1, 0]);
    assert_eq!(ovriga.antal.alla(), 9);
    // Grupperna och kontoplanens rad följer med.
    assert_eq!(alla.kontogrupper.len(), 70);
    assert_eq!(alla.kalla, urval::KALLA);
    assert_eq!(alla.antal_fran_borjan, 130);
    assert_eq!(alla.skapad_av, "Anna Andersson");
    assert_eq!(alla.skapad_at.to_string(), AT);

    // Utan kontoplan.
    let empty = Setup::new().await;
    let vy = empty
        .kontoplan()
        .read(ANNA, &empty.id, &Filter::default())
        .await
        .unwrap();
    assert_eq!(vy.organisation.name, "Exempel AB");
    assert!(vy.kontoplan.is_none());
}

/// Krav J8: bara genom användarens koppling, och filen stängs efter varje anrop.
#[tokio::test]
async fn access() {
    let setup = Setup::created().await;
    let k = setup.kontoplan();
    let unknown = OrganisationId::parse("V1StGXR8_Z5jdHi6B-myT").unwrap();
    let before = (
        setup.count("konto").await,
        setup.count("kontohandelse").await,
        setup
            .rows("SELECT namn || aktiv FROM konto ORDER BY nummer")
            .await,
    );
    for id in [&setup.id, &unknown] {
        assert!(matches!(k.create(BERTIL, id).await, Err(Error::NotFound)));
        assert!(matches!(
            k.read(BERTIL, id, &Filter::default()).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            k.konto(BERTIL, id, 1930).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            k.add(BERTIL, id, &nytt("6994", "Test")).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            k.change(BERTIL, id, 1930, "Bank", false).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            k.remove(BERTIL, id, 1930).await,
            Err(Error::NotFound)
        ));
    }
    let after = (
        setup.count("konto").await,
        setup.count("kontohandelse").await,
        setup
            .rows("SELECT namn || aktiv FROM konto ORDER BY nummer")
            .await,
    );
    assert_eq!(after, before);

    let wal = std::path::PathBuf::from(format!("{}-wal", setup.path().display()));
    let id = &setup.id;
    k.read(ANNA, id, &Filter::default()).await.unwrap();
    assert!(!wal.exists());
    k.konto(ANNA, id, 1930).await.unwrap();
    assert!(!wal.exists());
    k.add(ANNA, id, &nytt("6994", "Test")).await.unwrap();
    assert!(!wal.exists());
    k.change(ANNA, id, 6994, "Prov", false).await.unwrap();
    assert!(!wal.exists());
    k.remove(ANNA, id, 6994).await.unwrap();
    assert!(!wal.exists());
    assert!(k.create(ANNA, id).await.is_err());
    assert!(!wal.exists());
    let fresh = Setup::new().await;
    fresh.kontoplan().create(ANNA, &fresh.id).await.unwrap();
    assert!(!std::path::PathBuf::from(format!("{}-wal", fresh.path().display())).exists());
}

/// Ett konto när kontoplanen läses ur händelserna.
#[derive(Debug, PartialEq, Eq)]
struct Historiskt {
    namn: String,
    aktiv: bool,
    kontogrupp: i64,
    fran_urvalet: bool,
}

/// Kontoplanen som den var efter händelsen `upto`, byggd ur `kontohandelse` ensam (krav H4).
async fn replay(setup: &Setup, upto: i64) -> BTreeMap<i64, Historiskt> {
    let mut conn = organisation::open_file(&setup.path()).await.unwrap();
    type Row = (
        String,
        Option<i64>,
        Option<String>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT typ, nummer, namn_efter, kontogrupp, fran_urvalet, aktiv
         FROM kontohandelse WHERE id <= ? ORDER BY id",
    )
    .bind(upto)
    .fetch_all(&mut conn)
    .await
    .unwrap();
    sqlx::Connection::close(conn).await.unwrap();
    let mut konton = BTreeMap::new();
    for (typ, nummer, namn_efter, kontogrupp, fran_urvalet, aktiv) in rows {
        match typ.as_str() {
            "fran_urvalet" | "tillagt" => {
                konton.insert(
                    nummer.unwrap(),
                    Historiskt {
                        namn: namn_efter.unwrap(),
                        aktiv: aktiv == Some(1),
                        kontogrupp: kontogrupp.unwrap(),
                        fran_urvalet: fran_urvalet == Some(1),
                    },
                );
            }
            "namn_andrat" => {
                konton.get_mut(&nummer.unwrap()).unwrap().namn = namn_efter.unwrap();
            }
            "inaktiverat" | "aktiverat" => {
                konton.get_mut(&nummer.unwrap()).unwrap().aktiv = typ == "aktiverat";
            }
            "borttaget" => {
                konton.remove(&nummer.unwrap()).unwrap();
            }
            _ => {}
        }
    }
    konton
}

/// Krav H4 och H5: historiken räcker för att läsa kontoplanen vid en tidpunkt.
#[tokio::test]
async fn history() {
    let setup = Setup::created().await;
    let k = setup.kontoplan();
    let id = &setup.id;
    let created = setup.last_event().await;

    // Användaren byter namn efter att kontoplanen har skapats.
    let mut tx = setup.db.begin_write().await.unwrap();
    sqlx::query("UPDATE user_account SET name = 'Anna Svensson' WHERE id = 1")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    k.add(ANNA, id, &nytt("6994", "Testkonto")).await.unwrap();
    let before_changes = setup.last_event().await;
    k.change(ANNA, id, 1930, "Bank", true).await.unwrap();
    k.remove(ANNA, id, 1940).await.unwrap();
    // Nekade försök ger inga händelser.
    let after_changes = setup.last_event().await;
    assert!(k.remove(ANNA, id, 1940).await.is_err());
    assert!(k.add(ANNA, id, &nytt("1930", "Bank")).await.is_err());
    assert!(k.change(ANNA, id, 1940, "Bank", true).await.is_err());
    assert!(k.change(ANNA, id, 1930, "Bank", true).await.is_ok());
    assert!(k.create(ANNA, id).await.is_err());
    assert_eq!(setup.last_event().await, after_changes);

    // De gamla händelserna har det gamla namnet.
    assert_eq!(
        setup
            .rows(&format!(
                "SELECT DISTINCT user_name FROM kontohandelse WHERE id <= {created}"
            ))
            .await,
        ["Anna Andersson"]
    );
    assert_eq!(
        setup
            .rows(&format!(
                "SELECT DISTINCT user_name FROM kontohandelse WHERE id > {created}"
            ))
            .await,
        ["Anna Svensson"]
    );

    // Kontoplanen före namnbytet och borttagningen.
    let then = replay(&setup, before_changes).await;
    assert_eq!(then.len(), 131);
    assert_eq!(then[&1930].namn, "Företagskonto");
    assert_eq!(
        then[&1940],
        Historiskt {
            namn: "Övriga bankkonton".to_owned(),
            aktiv: true,
            kontogrupp: 19,
            fran_urvalet: true,
        }
    );
    assert!(!then[&6994].fran_urvalet);
    // Och i dag, som den står i `konto`.
    let now = replay(&setup, after_changes).await;
    assert_eq!(now.len(), 130);
    assert_eq!(now[&1930].namn, "Bank");
    assert!(!now.contains_key(&1940));
    let konto: Vec<String> = setup
        .rows("SELECT nummer || ' ' || namn || ' ' || aktiv || ' ' || kontogrupp || ' ' || fran_urvalet FROM konto ORDER BY nummer")
        .await;
    let replayed: Vec<String> = now
        .iter()
        .map(|(nummer, konto)| {
            format!(
                "{nummer} {} {} {} {}",
                konto.namn,
                i64::from(konto.aktiv),
                konto.kontogrupp,
                i64::from(konto.fran_urvalet)
            )
        })
        .collect();
    assert_eq!(konto, replayed);

    // Kontots historik har den senaste först.
    let vy = k.konto(ANNA, id, 1930).await.unwrap();
    assert_eq!(vy.konto.bas_namn.as_deref(), Some("Företagskonto"));
    assert_eq!(
        (vy.kontogrupp.nummer, vy.kontogrupp.namn.as_str()),
        (19, "Kassa och bank")
    );
    let historik: Vec<_> = vy
        .historik
        .iter()
        .map(|h| {
            (
                h.typ,
                h.namn_fore.as_deref(),
                h.namn_efter.as_deref(),
                h.user_name.as_str(),
                h.at.to_string(),
                h.forslag.is_none(),
            )
        })
        .collect();
    assert_eq!(
        historik,
        [
            (
                HandelseTyp::NamnAndrat,
                Some("Företagskonto"),
                Some("Bank"),
                "Anna Svensson",
                AT.to_owned(),
                true
            ),
            (
                HandelseTyp::FranUrvalet,
                None,
                Some("Företagskonto"),
                "Anna Andersson",
                AT.to_owned(),
                true
            ),
        ]
    );
    assert!(matches!(k.konto(ANNA, id, 1940).await, Err(Error::Gone)));
    let empty = Setup::new().await;
    assert!(matches!(
        empty.kontoplan().konto(ANNA, &empty.id, 1930).await,
        Err(Error::NoKontoplan)
    ));
}
