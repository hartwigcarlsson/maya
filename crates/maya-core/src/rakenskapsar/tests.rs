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

// Genom `maya-core`.

use jiff::civil::{Date, date};

use super::{Error, ForstaAr, Lage, NastaError, Period, Rakenskapsar, StangError};
use crate::{auth::Clock, organisation::OrganisationId};

/// Två användare och ett företag som användare 1 registrerade, med i dag 2026-12-22.
struct Setup {
    dir: TempDir,
    db: Database,
    id: OrganisationId,
}

impl Setup {
    async fn new() -> Self {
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
            .register(UserId(1), "556677-8899", "Exempel AB")
            .await
            .unwrap()
            .id;
        Self { dir, db, id }
    }

    /// Med klockan på `time` i UTC.
    fn at(&self, time: &str) -> Rakenskapsar {
        Rakenskapsar::new(&self.db, Clock::frozen_at(time.parse().unwrap()))
    }

    /// Med i dag 2026-12-22, kl. 14.00 svensk tid.
    fn today(&self) -> Rakenskapsar {
        self.at("2026-12-22T13:00:00Z")
    }

    fn on(&self, day: Date) -> Rakenskapsar {
        Rakenskapsar::new(&self.db, self.clock_at_one().moved_to(day))
    }

    fn clock_at_one(&self) -> Clock {
        Clock::frozen_at("2026-12-22T13:00:00Z".parse().unwrap())
    }

    fn path(&self) -> std::path::PathBuf {
        organisation::file_path(self.dir.path(), &self.id)
    }

    async fn file(&self) -> SqliteConnection {
        organisation::open_file(&self.path()).await.unwrap()
    }

    async fn count(&self, table: &str) -> i64 {
        let mut conn = self.file().await;
        let count =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                .fetch_one(&mut conn)
                .await
                .unwrap();
        sqlx::Connection::close(conn).await.unwrap();
        count
    }

    async fn rows(&self, query: &str) -> Vec<String> {
        let mut conn = self.file().await;
        let rows = sqlx::query_scalar(sqlx::AssertSqlSafe(query.to_owned()))
            .fetch_all(&mut conn)
            .await
            .unwrap();
        sqlx::Connection::close(conn).await.unwrap();
        rows
    }

    /// Ett aktiebolag med företagets första år `2025-07-15 – 2026-06-30`.
    async fn with_first_year(self) -> Self {
        self.today()
            .add_first(
                UserId(1),
                &self.id,
                &input("aktiebolag", None, true, "2025-07-15", "2026-06-30"),
            )
            .await
            .unwrap();
        self
    }
}

fn input(form: &str, svar: Option<bool>, forsta: bool, start: &str, slut: &str) -> ForstaAr {
    ForstaAr {
        form: form.to_owned(),
        svar,
        forsta,
        start: start.to_owned(),
        slut: slut.to_owned(),
    }
}

fn period(start: &str, slut: &str) -> Period {
    Period {
        start: start.parse().unwrap(),
        slut: slut.parse().unwrap(),
    }
}

fn fields(result: Result<Period, Error>) -> super::ForstaArErrors {
    match result {
        Err(Error::Fields(errors)) => errors,
        other => panic!("{other:?}"),
    }
}

/// Krav E2, E6, Y3–Y5: det första året med företagsformen.
#[tokio::test]
async fn first() {
    use super::{EndError, StartError};

    let setup = Setup::new().await;
    let r = setup.today();
    let user = UserId(1);
    let add = |input: ForstaAr| {
        let r = r.clone();
        let id = setup.id.clone();
        async move { r.add_first(user, &id, &input).await }
    };

    let errors = fields(add(input("", None, false, "", "")).await);
    assert!(errors.form && !errors.svar);
    assert_eq!(errors.period.start, Some(StartError::Missing));
    assert_eq!(errors.period.slut, Some(EndError::Missing));

    let errors = fields(
        add(input(
            "handelsbolag",
            None,
            false,
            "2026-01-01",
            "2026-12-31",
        ))
        .await,
    );
    assert!(!errors.form && errors.svar);

    let errors = fields(
        add(input(
            "handelsbolag",
            Some(true),
            false,
            "2026-07-01",
            "2027-06-30",
        ))
        .await,
    );
    assert_eq!(errors.period.slut, Some(EndError::NotDecember));
    let errors = fields(
        add(input(
            "handelsbolag",
            Some(true),
            true,
            "2025-07-15",
            "2026-06-30",
        ))
        .await,
    );
    assert_eq!(errors.period.slut, Some(EndError::NotDecember));
    let errors = fields(add(input("aktiebolag", None, false, "2025-07-15", "2026-06-30")).await);
    assert_eq!(errors.period.start, Some(StartError::NotFirstOfMonth));
    assert_eq!(setup.count("foretagsform").await, 0);
    assert_eq!(setup.count("handelse").await, 0);

    // Ett svar för en form utan frågan sparas inte (E5).
    let added = add(input(
        "aktiebolag",
        Some(true),
        true,
        "2025-07-15",
        "2026-06-30",
    ))
    .await;
    assert_eq!(added.unwrap(), period("2025-07-15", "2026-06-30"));
    assert_eq!(
        setup.rows("SELECT form || ' ' || coalesce(svar, 'NULL') || ' ' || kalenderar FROM foretagsform").await,
        ["aktiebolag NULL 0"]
    );
    assert_eq!(
        setup.rows("SELECT kind FROM handelse ORDER BY id").await,
        ["foretagsform", "skapat"]
    );
    assert!(matches!(
        add(input("aktiebolag", None, true, "2025-07-15", "2026-06-30")).await,
        Err(Error::AlreadyHasYear)
    ));
    assert_eq!(setup.count("handelse").await, 2);

    // Efter att det enda året tagits bort ligger formen kvar och ersätts av nästa första år.
    r.remove(user, &setup.id, date(2025, 7, 15)).await.unwrap();
    let oversikt = r.oversikt(user, &setup.id).await.unwrap();
    assert_eq!(oversikt.foretagsform.unwrap().form, super::Form::Aktiebolag);
    assert!(oversikt.ar.is_empty());
    add(input(
        "handelsbolag",
        Some(true),
        true,
        "2025-07-15",
        "2026-12-31",
    ))
    .await
    .unwrap();
    assert_eq!(
        setup.rows("SELECT form || ' ' || coalesce(svar, 'NULL') || ' ' || kalenderar FROM foretagsform").await,
        ["handelsbolag 1 1"]
    );
    assert_eq!(
        setup
            .rows("SELECT kind || ' ' || coalesce(form, start) FROM handelse ORDER BY id")
            .await,
        [
            "foretagsform aktiebolag",
            "skapat 2025-07-15",
            "borttaget 2025-07-15",
            "foretagsform handelsbolag",
            "skapat 2025-07-15"
        ]
    );
}

/// Går året inte att spara finns varken formen eller någon händelse (krav E2 och H1).
#[tokio::test]
async fn first_is_one_transaction() {
    let setup = Setup::new().await;
    // En trigger som stoppar varje nytt år, så att det sista steget i transaktionen faller.
    let mut conn = setup.file().await;
    sqlx::raw_sql(
        "CREATE TRIGGER stop BEFORE INSERT ON rakenskapsar BEGIN SELECT RAISE(ABORT, 'stopp'); END",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::Connection::close(conn).await.unwrap();

    let result = setup
        .today()
        .add_first(
            UserId(1),
            &setup.id,
            &input("aktiebolag", None, true, "2025-07-15", "2026-06-30"),
        )
        .await;

    assert!(matches!(result, Err(Error::File(_))), "{result:?}");
    assert_eq!(setup.count("foretagsform").await, 0);
    assert_eq!(setup.count("handelse").await, 0);
}

/// Krav Y6, Y7, Y12 och S26: nästa år.
#[tokio::test(flavor = "multi_thread")]
async fn next() {
    let setup = Setup::new().await.with_first_year().await;
    let r = setup.today();
    let user = UserId(1);
    let id = &setup.id;

    assert_eq!(
        r.add_next(user, id, date(2025, 7, 15)).await.unwrap(),
        period("2026-07-01", "2027-06-30")
    );
    assert_eq!(
        r.add_next(user, id, date(2026, 7, 1)).await.unwrap(),
        period("2027-07-01", "2028-06-30")
    );
    assert!(matches!(
        r.add_next(user, id, date(2027, 7, 1)).await,
        Err(Error::Nasta(NastaError::NotYet { start })) if start == date(2027, 7, 1)
    ));
    assert!(matches!(
        setup
            .on(date(2027, 6, 30))
            .add_next(user, id, date(2027, 7, 1))
            .await,
        Err(Error::Nasta(NastaError::NotYet { .. }))
    ));
    // Med en äldre start har något annat ändrats, med starten på året före det senaste
    // fanns det redan.
    assert!(matches!(
        r.add_next(user, id, date(2025, 7, 15)).await,
        Err(Error::Changed)
    ));
    assert!(matches!(
        r.add_next(user, id, date(2026, 7, 1)).await,
        Err(Error::AlreadyExists)
    ));
    assert_eq!(setup.count("rakenskapsar").await, 3);
    assert_eq!(
        setup
            .on(date(2027, 7, 1))
            .add_next(user, id, date(2027, 7, 1))
            .await
            .unwrap(),
        period("2028-07-01", "2029-06-30")
    );

    // Tio samtidiga försök med samma start ger ett nytt år.
    let r = setup.on(date(2028, 7, 1));
    let attempts: Vec<_> = (0..10)
        .map(|_| {
            let r = r.clone();
            let id = id.clone();
            tokio::spawn(async move { r.add_next(user, &id, date(2028, 7, 1)).await })
        })
        .collect();
    let (mut added, mut exists) = (0, 0);
    for attempt in attempts {
        match attempt.await.unwrap() {
            Ok(added_year) => {
                assert_eq!(added_year, period("2029-07-01", "2030-06-30"));
                added += 1;
            }
            Err(Error::AlreadyExists) => exists += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((added, exists), (1, 9));
    assert_eq!(setup.count("rakenskapsar").await, 5);
}

/// Krav L1–L4: stängning.
#[tokio::test]
async fn close() {
    let setup = Setup::new().await;
    let user = UserId(1);
    let id = &setup.id;
    let r = setup.today();
    r.add_first(
        user,
        id,
        &input("aktiebolag", None, true, "2024-07-15", "2025-06-30"),
    )
    .await
    .unwrap();
    r.add_next(user, id, date(2024, 7, 15)).await.unwrap();
    r.add_next(user, id, date(2025, 7, 1)).await.unwrap();

    // 2026-07-01 – 2027-06-30 pågår.
    assert!(matches!(
        r.close(user, id, date(2026, 7, 1)).await,
        Err(Error::Stang(StangError::NotEnded))
    ));
    // Det äldsta året har tagit slut och stängs.
    r.close(user, id, date(2024, 7, 15)).await.unwrap();
    let oversikt = r.oversikt(user, id).await.unwrap();
    assert_eq!(
        oversikt.ar.iter().filter(|ar| ar.stangt.is_none()).count(),
        2
    );

    // Det yngre av två år som har tagit slut ger OlderOpen. Det äldre är redan stängt ovan,
    // så ett nytt företag prövar ordningen.
    let setup = Setup::new().await;
    let id = &setup.id;
    let r = setup.today();
    r.add_first(
        user,
        id,
        &input("aktiebolag", None, true, "2024-07-15", "2025-06-30"),
    )
    .await
    .unwrap();
    r.add_next(user, id, date(2024, 7, 15)).await.unwrap();
    assert!(matches!(
        setup
            .on(date(2025, 6, 30))
            .close(user, id, date(2024, 7, 15))
            .await,
        Err(Error::Stang(StangError::NotEnded))
    ));
    assert!(matches!(
        r.close(user, id, date(2025, 7, 1)).await,
        Err(Error::Stang(StangError::OlderOpen))
    ));
    assert_eq!(
        setup
            .on(date(2025, 7, 1))
            .close(user, id, date(2024, 7, 15))
            .await
            .unwrap(),
        period("2024-07-15", "2025-06-30")
    );
    assert!(matches!(
        r.close(user, id, date(2024, 7, 15)).await,
        Err(Error::Stang(StangError::AlreadyClosed))
    ));
    assert!(matches!(
        r.close(user, id, date(2023, 7, 1)).await,
        Err(Error::Changed)
    ));
    r.add_next(user, id, date(2025, 7, 1)).await.unwrap();
    // Flera år kan vara öppna samtidigt (L3).
    let oversikt = r.oversikt(user, id).await.unwrap();
    assert_eq!(
        oversikt.ar.iter().filter(|ar| ar.stangt.is_none()).count(),
        2
    );
    let stangt = oversikt.ar.last().unwrap().stangt.clone().unwrap();
    assert_eq!(stangt.by_name, "Anna Andersson");
    let at = setup
        .rows("SELECT stangt_at FROM rakenskapsar WHERE stangt_at IS NOT NULL")
        .await;
    assert_eq!(at.len(), 1);
    assert!(at[0].ends_with('Z') && at[0].len() == 20, "{at:?}");
    assert_eq!(
        setup
            .rows("SELECT at FROM handelse WHERE kind = 'stangt'")
            .await,
        at
    );
    assert_eq!(stangt.at, at[0].parse().unwrap());
}

/// Krav Y10: borttagning.
#[tokio::test]
async fn remove() {
    let setup = Setup::new().await.with_first_year().await;
    let user = UserId(1);
    let id = &setup.id;
    let r = setup.today();
    r.add_next(user, id, date(2025, 7, 15)).await.unwrap();

    assert!(matches!(
        r.remove(user, id, date(2025, 7, 15)).await,
        Err(Error::NotRemovable)
    ));
    assert_eq!(
        r.remove(user, id, date(2026, 7, 1)).await.unwrap(),
        period("2026-07-01", "2027-06-30")
    );
    assert_eq!(
        setup
            .rows(
                "SELECT kind || ' ' || start FROM handelse WHERE start = '2026-07-01' ORDER BY id"
            )
            .await,
        ["skapat 2026-07-01", "borttaget 2026-07-01"]
    );
    r.close(user, id, date(2025, 7, 15)).await.unwrap();
    assert!(matches!(
        r.remove(user, id, date(2025, 7, 15)).await,
        Err(Error::NotRemovable)
    ));
    assert!(matches!(
        r.remove(user, id, date(2026, 7, 1)).await,
        Err(Error::Changed)
    ));
    assert_eq!(setup.count("rakenskapsar").await, 1);
}

/// Krav H1 och H2: händelser med användarens namn vid tillfället.
#[tokio::test]
async fn events() {
    let setup = Setup::new().await.with_first_year().await;
    let user = UserId(1);
    let id = &setup.id;
    let r = setup.today();
    r.add_next(user, id, date(2025, 7, 15)).await.unwrap();
    r.remove(user, id, date(2026, 7, 1)).await.unwrap();
    let mut tx = setup.db.begin_write().await.unwrap();
    sqlx::query("UPDATE user_account SET name = 'Anna Svensson' WHERE id = 1")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    r.close(user, id, date(2025, 7, 15)).await.unwrap();
    // Ett nekat försök ger ingen rad.
    assert!(r.remove(user, id, date(2025, 7, 15)).await.is_err());

    assert_eq!(
        setup
            .rows(
                "SELECT kind || ' ' || coalesce(form, '-') || ' ' || coalesce(svar, '-') || ' '
                        || coalesce(start, '-') || ' ' || coalesce(slut, '-') || ' '
                        || coalesce(forsta, '-') || ' ' || at || ' ' || user_id || ' ' || user_name
                 FROM handelse ORDER BY id"
            )
            .await,
        [
            "foretagsform aktiebolag - - - - 2026-12-22T13:00:00Z 1 Anna Andersson",
            "skapat - - 2025-07-15 2026-06-30 1 2026-12-22T13:00:00Z 1 Anna Andersson",
            "skapat - - 2026-07-01 2027-06-30 0 2026-12-22T13:00:00Z 1 Anna Andersson",
            "borttaget - - 2026-07-01 2027-06-30 0 2026-12-22T13:00:00Z 1 Anna Andersson",
            "stangt - - 2025-07-15 2026-06-30 1 2026-12-22T13:00:00Z 1 Anna Svensson",
        ]
    );
}

/// Krav Y11 och D24: bara genom användarens koppling, och filen stängs efter varje anrop.
#[tokio::test]
async fn access() {
    let setup = Setup::new().await.with_first_year().await;
    let r = setup.today();
    let other = UserId(2);
    let unknown = OrganisationId::parse("V1StGXR8_Z5jdHi6B-myT").unwrap();
    let before = setup.count("handelse").await;
    for id in [&setup.id, &unknown] {
        assert!(matches!(r.oversikt(other, id).await, Err(Error::NotFound)));
        assert!(matches!(
            r.add_first(
                other,
                id,
                &input("aktiebolag", None, false, "2026-01-01", "2026-12-31")
            )
            .await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            r.add_next(other, id, date(2025, 7, 15)).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            r.close(other, id, date(2025, 7, 15)).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            r.remove(other, id, date(2025, 7, 15)).await,
            Err(Error::NotFound)
        ));
    }
    assert_eq!(setup.count("handelse").await, before);

    let wal = std::path::PathBuf::from(format!("{}-wal", setup.path().display()));
    let user = UserId(1);
    r.oversikt(user, &setup.id).await.unwrap();
    assert!(!wal.exists());
    r.add_next(user, &setup.id, date(2025, 7, 15))
        .await
        .unwrap();
    assert!(!wal.exists());
    r.remove(user, &setup.id, date(2026, 7, 1)).await.unwrap();
    assert!(!wal.exists());
    r.close(user, &setup.id, date(2025, 7, 15)).await.unwrap();
    assert!(!wal.exists());
}

/// Krav Y5, Y7 och L1: i dag räknas i svensk tid.
#[tokio::test]
async fn today_is_swedish() {
    let setup = Setup::new().await;
    let user = UserId(1);
    let id = &setup.id;
    setup
        .today()
        .add_first(
            user,
            id,
            &input("aktiebolag", None, false, "2026-01-01", "2026-12-31"),
        )
        .await
        .unwrap();
    // 23.30 svensk tid den 31 december.
    let evening = setup.at("2026-12-31T22:30:00Z");
    assert_eq!(evening.today(), date(2026, 12, 31));
    assert!(matches!(
        evening.close(user, id, date(2026, 1, 1)).await,
        Err(Error::Stang(StangError::NotEnded))
    ));
    // 00.30 svensk tid den 1 januari.
    let night = setup.at("2026-12-31T23:30:00Z");
    assert_eq!(night.today(), date(2027, 1, 1));
    assert_eq!(
        night.add_next(user, id, date(2026, 1, 1)).await.unwrap(),
        period("2027-01-01", "2027-12-31")
    );
    night.close(user, id, date(2026, 1, 1)).await.unwrap();
    let oversikt = night.oversikt(user, id).await.unwrap();
    assert_eq!(oversikt.today, date(2027, 1, 1));
    assert_eq!(
        oversikt.senaste().unwrap().lage(oversikt.today),
        Lage::Pagar
    );
}
