//! Användare: e-postadress, namn och WebAuthn user handle.

use jiff::Timestamp;
use sqlx::{Sqlite, SqliteExecutor, Transaction};
use webauthn_rs::prelude::Uuid;

#[cfg(test)]
use super::{Actor, CodeTarget};
use super::{AuthError, db_time, parse_time};

const EMAIL_MAX: usize = 254;
const NAME_MAX: usize = 100;

/// En användares id. Ett heltal som aldrig återanvänds (krav A1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UserId(pub i64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    pub user_handle: Uuid,
    pub email: String,
    pub name: String,
    pub created_at: Timestamp,
}

impl User {
    /// Initialerna för kontoknappen, högst två: "Anna Andersson" ger "AA".
    pub fn initials(&self) -> String {
        self.name
            .split_whitespace()
            .filter_map(|word| word.chars().next())
            .take(2)
            .flat_map(char::to_uppercase)
            .collect()
    }
}

/// Ett fält som inte går att använda. Sidan visar felet under fältet (krav W12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldError {
    CodeMissing,
    NameMissing,
    NameTooLong,
    EmailInvalid,
    EmailTaken,
}

/// En e-postadress med gemener, med ett @ och högst 254 tecken (krav A2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Email(String);

impl Email {
    pub fn parse(input: &str) -> Result<Self, FieldError> {
        let email = input.trim().to_lowercase();
        let valid = email.chars().count() <= EMAIL_MAX
            && !email.chars().any(char::is_whitespace)
            && email
                .split_once('@')
                .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty());
        if valid {
            Ok(Self(email))
        } else {
            Err(FieldError::EmailInvalid)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Ett namn med 1 till 100 tecken, utan blanksteg i början och slutet (krav A3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name(String);

impl Name {
    pub fn parse(input: &str) -> Result<Self, FieldError> {
        let name = input.trim();
        match name.chars().count() {
            0 => Err(FieldError::NameMissing),
            1..=NAME_MAX => Ok(Self(name.to_owned())),
            _ => Err(FieldError::NameTooLong),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

struct Row {
    id: i64,
    user_handle: String,
    email: String,
    name: String,
    created_at: String,
}

impl TryFrom<Row> for User {
    type Error = AuthError;

    fn try_from(row: Row) -> Result<Self, AuthError> {
        Ok(Self {
            id: UserId(row.id),
            user_handle: row
                .user_handle
                .parse()
                .map_err(|_| AuthError::Corrupt(format!("ogiltigt user handle för {}", row.id)))?,
            email: row.email,
            name: row.name,
            created_at: parse_time(&row.created_at)?,
        })
    }
}

pub(super) async fn by_id(
    db: impl SqliteExecutor<'_>,
    id: UserId,
) -> Result<Option<User>, AuthError> {
    sqlx::query_as!(
        Row,
        "SELECT id, user_handle, email, name, created_at FROM user_account WHERE id = ?",
        id.0
    )
    .fetch_optional(db)
    .await?
    .map(User::try_from)
    .transpose()
}

pub(super) async fn by_email(
    db: impl SqliteExecutor<'_>,
    email: &Email,
) -> Result<Option<User>, AuthError> {
    let email = email.as_str();
    sqlx::query_as!(
        Row,
        "SELECT id, user_handle, email, name, created_at FROM user_account WHERE email = ?",
        email
    )
    .fetch_optional(db)
    .await?
    .map(User::try_from)
    .transpose()
}

pub(super) async fn by_handle(
    db: impl SqliteExecutor<'_>,
    user_handle: Uuid,
) -> Result<Option<User>, AuthError> {
    let user_handle = user_handle.to_string();
    sqlx::query_as!(
        Row,
        "SELECT id, user_handle, email, name, created_at FROM user_account WHERE user_handle = ?",
        user_handle
    )
    .fetch_optional(db)
    .await?
    .map(User::try_from)
    .transpose()
}

/// Lägger till en användare. En adress som redan finns ger `EmailTaken`, och raden som finns
/// ändras inte: tabellen används aldrig med `INSERT OR REPLACE` (krav A4).
pub(super) async fn insert(
    tx: &mut Transaction<'static, Sqlite>,
    user_handle: Uuid,
    email: &Email,
    name: &Name,
    now: Timestamp,
) -> Result<User, AuthError> {
    let (handle, email_text, name_text, created_at) = (
        user_handle.to_string(),
        email.as_str(),
        name.as_str(),
        db_time(now),
    );
    let id = sqlx::query_scalar!(
        "INSERT INTO user_account (user_handle, email, name, created_at)
         VALUES (?, ?, ?, ?) RETURNING id",
        handle,
        email_text,
        name_text,
        created_at
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            AuthError::Field(FieldError::EmailTaken)
        }
        _ => AuthError::Database(error),
    })?;
    Ok(User {
        id: UserId(id),
        user_handle,
        email: email_text.to_owned(),
        name: name_text.to_owned(),
        created_at: now,
    })
}

impl super::Auth {
    pub async fn user_by_email(&self, email: &str) -> Result<Option<User>, AuthError> {
        match Email::parse(email) {
            Ok(email) => by_email(self.db.read(), &email).await,
            Err(_) => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use sqlx::Row;

    use super::*;
    use crate::auth::tests::Setup;

    #[test]
    fn user_fields_are_normalized() {
        assert_eq!(
            Email::parse(" Anna@Example.SE ").unwrap().as_str(),
            "anna@example.se"
        );
        assert_eq!(
            Name::parse("  Anna Andersson ").unwrap().as_str(),
            "Anna Andersson"
        );
        let longest = format!("{}@example.se", "a".repeat(254 - 11));
        assert_eq!(Email::parse(&longest).unwrap().as_str().len(), 254);
        assert!(Name::parse(&"å".repeat(100)).is_ok());
    }

    #[test]
    fn user_fields_are_rejected() {
        let too_long = format!("{}@example.se", "a".repeat(255 - 11));
        for email in ["", "anna", "anna.example.se", too_long.as_str()] {
            assert_eq!(
                Email::parse(email),
                Err(FieldError::EmailInvalid),
                "{email}"
            );
        }
        assert_eq!(Name::parse("   "), Err(FieldError::NameMissing));
        assert_eq!(Name::parse(&"å".repeat(101)), Err(FieldError::NameTooLong));
    }

    #[tokio::test]
    async fn user_fields_email_is_unique_regardless_of_case() {
        let setup = Setup::new().await;
        let anna = setup
            .create_account(&mut setup.device(), "Anna Andersson", "Anna@Example.SE")
            .await;
        assert_eq!(anna.user.email, "anna@example.se");

        let code = setup
            .auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await
            .unwrap();
        let error = setup
            .auth
            .start_new_account(&code.code.to_string(), "Anna A", "ANNA@example.se")
            .await
            .unwrap_err();

        assert!(
            matches!(error, AuthError::Field(FieldError::EmailTaken)),
            "{error}"
        );
        let row = sqlx::query("SELECT typeof(id), created_at FROM user_account")
            .fetch_one(setup.auth.database().read())
            .await
            .unwrap();
        assert_eq!(row.get::<String, _>(0), "integer");
        let created_at: String = row.get(1);
        assert!(created_at.ends_with('Z'), "{created_at}");
        assert_eq!(
            created_at.parse::<Timestamp>().unwrap(),
            anna.user.created_at
        );
    }

    #[tokio::test]
    async fn user_is_permanent() {
        let setup = Setup::new().await;
        setup
            .create_account(&mut setup.device(), "Anna Andersson", "anna@example.se")
            .await;

        for statement in [
            "DELETE FROM user_account",
            "UPDATE user_account SET id = 2",
            "INSERT INTO user_account (user_handle, email, name, created_at)
             VALUES ('x', 'anna@example.se', 'Någon annan', '2026-12-20T12:00:00Z')",
        ] {
            let result = setup.execute(statement).await;
            assert!(result.is_err(), "{statement} gick igenom");
        }
        let row = sqlx::query("SELECT id, name FROM user_account")
            .fetch_one(setup.auth.database().read())
            .await
            .unwrap();
        assert_eq!(row.get::<i64, _>(0), 1);
        assert_eq!(row.get::<String, _>(1), "Anna Andersson");
    }

    #[test]
    fn user_initials() {
        let user = |name: &str| User {
            id: UserId(1),
            user_handle: Uuid::new_v4(),
            email: "a@b".into(),
            name: name.into(),
            created_at: Timestamp::UNIX_EPOCH,
        };
        assert_eq!(user("Anna Andersson").initials(), "AA");
        assert_eq!(user("åsa").initials(), "Å");
        assert_eq!(user("Anna Maria Andersson").initials(), "AM");
    }

    #[tokio::test]
    async fn user_handle_is_random() {
        let setup = Setup::new().await;
        let first = setup
            .create_account(&mut setup.device(), "Anna Andersson", "anna@example.se")
            .await
            .user;
        let second = setup
            .create_account(&mut setup.device(), "Anna Andersson", "anna2@example.se")
            .await
            .user;

        assert_ne!(first.user_handle, second.user_handle);
        for user in [&first, &second] {
            assert_eq!(user.user_handle.get_version_num(), 4);
            let handle = user.user_handle.to_string();
            assert!(
                !handle.contains("anna") && !handle.contains("Anna"),
                "{handle}"
            );
        }
    }
}
