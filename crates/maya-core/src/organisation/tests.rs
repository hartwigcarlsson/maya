//! Registret och företagens filer (krav Q3 och Q7).

use tempfile::{TempDir, tempdir};

use super::*;
use crate::Database;

struct Setup {
    // Hålls kvar tills testet är klart, så att katalogen inte tas bort.
    _dir: TempDir,
    db: Database,
    organisations: Organisations,
}

impl Setup {
    async fn new() -> Self {
        Self::with_ids(Ids::Random).await
    }

    async fn with_ids(ids: Ids) -> Self {
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();
        for id in [1, 2] {
            let mut tx = db.begin_write().await.unwrap();
            sqlx::query(
                "INSERT INTO user_account (id, user_handle, email, name, created_at)
                 VALUES (?, ?, ?, ?, '2026-12-20T12:00:00Z')",
            )
            .bind(id)
            .bind(format!("00000000-0000-4000-8000-00000000000{id}"))
            .bind(format!("user{id}@example.se"))
            .bind(format!("Användare {id}"))
            .execute(&mut *tx)
            .await
            .unwrap();
            tx.commit().await.unwrap();
        }
        let organisations = Organisations::with_ids(&db, ids);
        Self {
            _dir: dir,
            db,
            organisations,
        }
    }

    async fn register(
        &self,
        user: i64,
        number: &str,
        name: &str,
    ) -> Result<Organisation, RegisterError> {
        self.organisations
            .register(UserId(user), number, name)
            .await
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(self.db.read())
            .await
            .unwrap()
    }

    /// Kör en sats i en egen skrivtransaktion och svarar med om den gick igenom.
    async fn execute(&self, statement: &str) -> Result<(), sqlx::Error> {
        let mut tx = self.db.begin_write().await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(statement.to_owned()))
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }
}

/// Ett giltigt organisationsnummer som börjar med 556 och slutar med en kontrollsiffra.
fn number(serial: u32) -> String {
    let body = format!("556{serial:06}");
    let sum: u32 = body
        .chars()
        .enumerate()
        .map(|(index, digit)| {
            let digit = digit.to_digit(10).unwrap() * if index % 2 == 0 { 2 } else { 1 };
            digit / 10 + digit % 10
        })
        .sum();
    format!("{body}{}", (10 - sum % 10) % 10)
}

fn fields(error: Result<Organisation, RegisterError>) -> FieldErrors {
    match error {
        Err(RegisterError::Fields(fields)) => fields,
        other => panic!("väntade fel i fälten, fick {other:?}"),
    }
}

#[test]
fn test_numbers_are_valid() {
    for serial in [0, 1, 42, 999_999] {
        let digits = number(serial);
        assert_eq!(
            Organisationsnummer::parse(&digits).unwrap().digits(),
            digits
        );
    }
}

#[tokio::test]
async fn access() {
    let setup = Setup::new().await;

    let registered = setup
        .register(1, "556677-8899", "Exempel AB")
        .await
        .unwrap();
    assert_eq!(registered.organisationsnummer.digits(), "5566778899");
    assert_eq!(registered.name, "Exempel AB");
    assert_eq!(registered.registered_by, UserId(1));
    assert_eq!(registered.registered_by_name, "Användare 1");
    assert_eq!(setup.count("organisation").await, 1);
    assert_eq!(setup.count("organisation_user").await, 1);

    // Samma nummer igen, från samma användare och från en annan (krav F2 och W32).
    let again = fields(setup.register(1, "5566778899", "Annat AB").await);
    assert_eq!(
        again.number,
        Some(NumberProblem::Taken {
            id: registered.id.clone(),
            name: "Exempel AB".to_owned()
        })
    );
    let other = fields(setup.register(2, "16 5566778899", "Annat AB").await);
    assert_eq!(other.number, Some(NumberProblem::TakenByOther));
    assert_eq!(setup.count("organisation").await, 1);

    // Bara den kopplade användaren ser företaget (krav F5).
    let organisations = &setup.organisations;
    assert_eq!(
        organisations.list(UserId(1)).await.unwrap(),
        std::slice::from_ref(&registered)
    );
    assert_eq!(
        organisations.get(UserId(1), &registered.id).await.unwrap(),
        Some(registered.clone())
    );
    assert!(organisations.list(UserId(2)).await.unwrap().is_empty());
    assert_eq!(
        organisations.get(UserId(2), &registered.id).await.unwrap(),
        None
    );
    let unknown = OrganisationId::parse("V1StGXR8_Z5jdHi6B-myT").unwrap();
    assert_eq!(organisations.get(UserId(1), &unknown).await.unwrap(), None);
}

#[tokio::test]
async fn permanent() {
    let setup = Setup::new().await;
    let registered = setup.register(1, &number(1), "Exempel AB").await.unwrap();
    let id = registered.id.as_str();
    let taken = number(1);
    let free = number(2);

    for statement in [
        "DELETE FROM organisation".to_owned(),
        "UPDATE organisation SET id = 'V1StGXR8_Z5jdHi6B-myT'".to_owned(),
        format!("UPDATE organisation SET organisationsnummer = '{free}'"),
        "UPDATE organisation SET registered_at = '2000-01-01T00:00:00Z'".to_owned(),
        "UPDATE organisation SET registered_by = 2".to_owned(),
        "UPDATE organisation_user SET created_at = '2000-01-01T00:00:00Z'".to_owned(),
        "UPDATE organisation_user SET user_id = 2".to_owned(),
        "UPDATE organisation_user SET organisation_id = organisation_id".to_owned(),
        "DELETE FROM organisation_user".to_owned(),
        // Ett nummer som finns, ett andra par och kopplingar till sådant som inte finns.
        format!(
            "INSERT INTO organisation (id, organisationsnummer, name, registered_at, registered_by)
             VALUES ('V1StGXR8_Z5jdHi6B-myT', '{taken}', 'X', '2026-12-21T12:00:00Z', 1)"
        ),
        format!(
            "INSERT INTO organisation_user (organisation_id, user_id, created_at)
             VALUES ('{id}', 1, '2026-12-21T12:00:00Z')"
        ),
        format!(
            "INSERT INTO organisation (id, organisationsnummer, name, registered_at, registered_by)
             VALUES ('V1StGXR8_Z5jdHi6B-myT', '{free}', 'X', '2026-12-21T12:00:00Z', 99)"
        ),
        "INSERT INTO organisation_user (organisation_id, user_id, created_at)
         VALUES ('V1StGXR8_Z5jdHi6B-myT', 1, '2026-12-21T12:00:00Z')"
            .to_owned(),
        format!(
            "INSERT INTO organisation_user (organisation_id, user_id, created_at)
             VALUES ('{id}', 99, '2026-12-21T12:00:00Z')"
        ),
        // Ett id och ett nummer som inte har rätt form.
        format!(
            "INSERT INTO organisation (id, organisationsnummer, name, registered_at, registered_by)
             VALUES ('kort', '{free}', 'X', '2026-12-21T12:00:00Z', 1)"
        ),
        "INSERT INTO organisation (id, organisationsnummer, name, registered_at, registered_by)
         VALUES ('V1StGXR8_Z5jdHi6B-myT', '556677-889', 'X', '2026-12-21T12:00:00Z', 1)"
            .to_owned(),
    ] {
        let result = setup.execute(&statement).await;
        assert!(result.is_err(), "gick igenom: {statement}");
    }

    assert_eq!(setup.count("organisation").await, 1);
    assert_eq!(setup.count("organisation_user").await, 1);
    assert_eq!(
        setup
            .organisations
            .get(UserId(1), &registered.id)
            .await
            .unwrap(),
        Some(registered)
    );
}

#[tokio::test]
async fn name() {
    let setup = Setup::new().await;

    let trimmed = setup
        .register(1, &number(1), "  Exempel AB  ")
        .await
        .unwrap();
    assert_eq!(trimmed.name, "Exempel AB");

    let both = fields(setup.register(1, "", "   ").await);
    assert_eq!(
        both.number,
        Some(NumberProblem::Invalid(NumberError::Missing))
    );
    assert_eq!(both.name, Some(NameError::Missing));

    let longest = "å".repeat(200);
    let registered = setup.register(1, &number(2), &longest).await.unwrap();
    assert_eq!(registered.name, longest);
    let too_long = fields(setup.register(1, &number(3), &"å".repeat(201)).await);
    assert_eq!(
        too_long,
        FieldErrors {
            number: None,
            name: Some(NameError::TooLong)
        }
    );
    assert_eq!(setup.count("organisation").await, 2);
}

#[tokio::test]
async fn sorting() {
    let setup = Setup::new().await;
    let names = [
        "Öst AB",
        "ägare AB",
        "Å AB",
        "Alfa AB",
        "aa AB",
        "Zeta AB",
        "Beta AB",
    ];
    for (serial, name) in (1..).zip(names) {
        setup.register(1, &number(serial), name).await.unwrap();
    }

    let listed: Vec<String> = setup
        .organisations
        .list(UserId(1))
        .await
        .unwrap()
        .into_iter()
        .map(|organisation| organisation.name)
        .collect();

    assert_eq!(
        listed,
        [
            "aa AB",
            "Alfa AB",
            "Beta AB",
            "Zeta AB",
            "Å AB",
            "ägare AB",
            "Öst AB"
        ]
    );
}

/// Ett id som redan finns i registret används inte igen (krav F1).
#[tokio::test]
async fn taken_id_gives_new_id() {
    let first = "V1StGXR8_Z5jdHi6B-myT";
    let second = "Uakgb_J5m9g-0JDMbcJqL";
    let setup = Setup::with_ids(Ids::given(&[first, first, second])).await;

    let a = setup.register(1, &number(1), "A AB").await.unwrap();
    let b = setup.register(1, &number(2), "B AB").await.unwrap();

    assert_eq!(a.id.as_str(), first);
    assert_eq!(b.id.as_str(), second);
}

/// Filerna i `org/`, sorterade.
fn org_files(setup: &Setup) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(setup._dir.path().join(file::DIR)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn org_path(setup: &Setup, id: &OrganisationId) -> std::path::PathBuf {
    file::path(setup._dir.path(), id)
}

#[tokio::test]
async fn file_is_created() {
    let setup = Setup::new().await;
    let registered = setup
        .register(1, "556677-8899", "Exempel AB")
        .await
        .unwrap();

    // Ingen connection är öppen efter registreringen, så -wal och -shm är borta.
    assert_eq!(org_files(&setup), [format!("{}.db", registered.id)]);

    let mut conn = file::open(&org_path(&setup, &registered.id)).await.unwrap();
    let version: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(version, 4);
    let loose: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM pragma_table_list
         WHERE schema = 'main' AND type = 'table' AND strict = 0 AND name NOT LIKE 'sqlite!_%' ESCAPE '!'",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    assert_eq!(loose, ["_sqlx_migrations"]);
    let strict: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM pragma_table_list
         WHERE schema = 'main' AND type = 'table' AND strict = 1 ORDER BY name",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    assert_eq!(
        strict,
        [
            "foretagsform",
            "forslag",
            "forslag_andring",
            "handelse",
            "konto",
            "kontogrupp",
            "kontohandelse",
            "kontoplan",
            "leverantor",
            "leverantor_betalkonto",
            "leverantorforslag",
            "leverantorforslag_falt",
            "leverantorhandelse",
            "leverantorhandelse_falt",
            "organisation",
            "rakenskapsar",
        ]
    );
    let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(journal, "wal");
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, organisationsnummer, name FROM organisation")
            .fetch_all(&mut conn)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [(
            registered.id.to_string(),
            "5566778899".to_owned(),
            "Exempel AB".to_owned()
        )]
    );
}

#[tokio::test]
async fn file_row_is_permanent() {
    let setup = Setup::new().await;
    let registered = setup.register(1, &number(1), "Exempel AB").await.unwrap();
    let mut conn = file::open(&org_path(&setup, &registered.id)).await.unwrap();
    let free = number(2);

    for statement in [
        format!("INSERT INTO organisation VALUES ('Uakgb_J5m9g-0JDMbcJqL', '{free}', 'Annat AB')"),
        "DELETE FROM organisation".to_owned(),
        "UPDATE organisation SET id = 'Uakgb_J5m9g-0JDMbcJqL'".to_owned(),
        format!("UPDATE organisation SET organisationsnummer = '{free}'"),
    ] {
        let result = sqlx::query(sqlx::AssertSqlSafe(statement.clone()))
            .execute(&mut conn)
            .await;
        assert!(result.is_err(), "gick igenom: {statement}");
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM organisation")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn taken_number_creates_no_file() {
    let setup = Setup::new().await;
    setup.register(1, &number(1), "Exempel AB").await.unwrap();

    let again = fields(setup.register(1, &number(1), "Annat AB").await);

    assert!(matches!(again.number, Some(NumberProblem::Taken { .. })));
    assert_eq!(org_files(&setup).len(), 1);
}

#[tokio::test]
async fn failed_registry_write_removes_file() {
    let setup = Setup::new().await;
    // Ett företag som blev registrerat har sin fil, som städningen inte får röra.
    let first = setup.register(1, &number(2), "Första AB").await.unwrap();
    assert_eq!(org_files(&setup), [format!("{}.db", first.id)]);
    setup
        .execute(
            "CREATE TRIGGER stop BEFORE INSERT ON organisation_user
             BEGIN SELECT RAISE(ABORT, 'stoppad av testet'); END",
        )
        .await
        .unwrap();

    let result = setup.register(1, &number(1), "Exempel AB").await;

    assert!(
        matches!(result, Err(RegisterError::Database(_))),
        "{result:?}"
    );
    assert_eq!(setup.count("organisation").await, 1);
    assert_eq!(setup.count("organisation_user").await, 1);
    assert_eq!(org_files(&setup), [format!("{}.db", first.id)]);
}

#[tokio::test]
async fn existing_file_is_kept() {
    let kept = "V1StGXR8_Z5jdHi6B-myT";
    let setup = Setup::with_ids(Ids::given(&[kept])).await;
    let kept_id = OrganisationId::parse(kept).unwrap();
    let kept_path = org_path(&setup, &kept_id);
    std::fs::create_dir_all(kept_path.parent().unwrap()).unwrap();
    std::fs::write(&kept_path, "x").unwrap();

    // Registreringen misslyckas utan att röra filen (krav D13).
    let result = setup.register(1, &number(1), "Exempel AB").await;
    assert!(
        matches!(result, Err(RegisterError::File(file::FileError::Exists(_)))),
        "{result:?}"
    );
    assert_eq!(std::fs::read_to_string(&kept_path).unwrap(), "x");
    assert_eq!(setup.count("organisation").await, 0);

    // Städningen rör inte ett företag som finns i registret.
    let registered = setup.register(1, &number(2), "Annat AB").await.unwrap();
    let registered_path = org_path(&setup, &registered.id);
    assert_eq!(
        setup.organisations.clean_up(&registered.id).await,
        Cleanup::Kept
    );
    assert!(registered_path.is_file());

    // Går registret inte att läsa ligger filen kvar och loggas.
    setup.db.close().await;
    assert_eq!(
        setup.organisations.clean_up(&kept_id).await,
        Cleanup::Unknown
    );
    assert_eq!(std::fs::read_to_string(&kept_path).unwrap(), "x");
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_registration() {
    let setup = Setup::new().await;
    let tasks: Vec<_> = (0..2)
        .map(|index| {
            let organisations = setup.organisations.clone();
            let name = format!("Exempel {index} AB");
            tokio::spawn(async move {
                organisations
                    .register(UserId(1), "556677-8899", &name)
                    .await
            })
        })
        .collect();
    let mut results = Vec::new();
    for task in tasks {
        results.push(task.await.unwrap());
    }

    let registered: Vec<_> = results.iter().filter(|result| result.is_ok()).collect();
    assert_eq!(registered.len(), 1, "{results:?}");
    let refused = results.into_iter().find_map(Result::err).unwrap();
    assert!(
        matches!(
            refused,
            RegisterError::Fields(FieldErrors {
                number: Some(NumberProblem::Taken { .. }),
                name: None
            })
        ),
        "{refused:?}"
    );
    assert_eq!(setup.count("organisation").await, 1);
    assert_eq!(org_files(&setup).len(), 1);
}
