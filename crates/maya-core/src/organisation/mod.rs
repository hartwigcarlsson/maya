//! Företag: registret i `maya.db` och varje företags egen fil.
//!
//! Ett företag nås bara genom användarens koppling till det. Varje funktion här som lämnar ut
//! ett företag eller registrerar ett tar emot användarens id, och det finns ingen som hämtar
//! ett företag med bara dess id (krav F6).

mod id;
mod organisationsnummer;

#[cfg(test)]
mod tests;

use std::cmp::Ordering;

use jiff::Timestamp;
use tracing::info;

use crate::{Database, auth::UserId};

pub(crate) use id::Ids;
pub use id::OrganisationId;
pub use organisationsnummer::{NumberError, Organisationsnummer};

/// Namnet får ha högst så många tecken (krav F3).
const NAME_MAX: usize = 200;

/// Ett registrerat företag, som användaren är kopplad till.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Organisation {
    pub id: OrganisationId,
    pub organisationsnummer: Organisationsnummer,
    pub name: String,
    /// I hela sekunder, UTC.
    pub registered_at: Timestamp,
    pub registered_by: UserId,
    pub registered_by_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Missing,
    TooLong,
}

/// Felet för organisationsnumret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NumberProblem {
    Invalid(NumberError),
    /// Redan registrerat, och användaren är kopplad till företaget.
    Taken {
        id: OrganisationId,
        name: String,
    },
    /// Redan registrerat av en annan användare. Namnet lämnas inte ut (krav W32).
    TakenByOther,
}

/// Felen i fälten. Alla fält kontrolleras på en gång.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldErrors {
    pub number: Option<NumberProblem>,
    pub name: Option<NameError>,
}

#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
    #[error("fälten går inte att använda: {0:?}")]
    Fields(FieldErrors),
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error("registret: {0}")]
    Database(#[from] sqlx::Error),
}

/// Registret gick inte att läsa.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("registret: {0}")]
    Database(#[from] sqlx::Error),
    #[error("registret innehåller {0}")]
    Corrupt(String),
}

/// Registret och företagens filer.
#[derive(Clone, Debug)]
pub struct Organisations {
    db: Database,
    ids: Ids,
}

impl Organisations {
    pub fn new(db: &Database) -> Self {
        Self::with_ids(db, Ids::Random)
    }

    pub(crate) fn with_ids(db: &Database, ids: Ids) -> Self {
        Self {
            db: db.clone(),
            ids,
        }
    }

    /// Registrerar ett företag och kopplar användaren till det (krav F4).
    pub async fn register(
        &self,
        user: UserId,
        organisationsnummer: &str,
        name: &str,
    ) -> Result<Organisation, RegisterError> {
        let number = Organisationsnummer::parse(organisationsnummer);
        let name = parse_name(name);
        let mut errors = FieldErrors {
            number: number
                .as_ref()
                .err()
                .map(|error| NumberProblem::Invalid(*error)),
            name: name.as_ref().err().copied(),
        };
        if let Ok(number) = &number {
            errors.number = self.taken(user, number).await?;
        }
        let (Ok(number), Ok(name), None) = (number, name, &errors.number) else {
            return Err(self.refused(user, errors));
        };

        let id = self.new_id().await?;
        let registered_at = now();
        let mut tx = self.db.begin_write().await?;
        let (id_text, digits, registered_text) =
            (id.as_str(), number.digits(), db_time(registered_at));
        let inserted = sqlx::query!(
            "INSERT INTO organisation (id, organisationsnummer, name, registered_at, registered_by)
             VALUES (?, ?, ?, ?, ?)",
            id_text,
            digits,
            name,
            registered_text,
            user.0
        )
        .execute(&mut *tx)
        .await;
        if let Err(error) = inserted {
            drop(tx);
            // Numret hann registreras av någon annan (krav W32).
            return Err(match self.taken(user, &number).await? {
                Some(problem) => self.refused(
                    user,
                    FieldErrors {
                        number: Some(problem),
                        name: None,
                    },
                ),
                None => RegisterError::Database(error),
            });
        }
        sqlx::query!(
            "INSERT INTO organisation_user (organisation_id, user_id, created_at) VALUES (?, ?, ?)",
            id_text,
            user.0,
            registered_text
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        info!(user_id = user.0, organisation_id = %id, "nytt företag");

        self.get(user, &id).await?.ok_or_else(|| {
            ReadError::Corrupt(format!("inget företag {id} efter registreringen")).into()
        })
    }

    /// Användarens företag, sorterade efter namn (krav F5 och W27).
    pub async fn list(&self, user: UserId) -> Result<Vec<Organisation>, ReadError> {
        let rows = sqlx::query_as!(
            Row,
            "SELECT o.id, o.organisationsnummer, o.name, o.registered_at, o.registered_by,
                    u.name AS registered_by_name
             FROM organisation_user AS ou
             JOIN organisation AS o ON o.id = ou.organisation_id
             JOIN user_account AS u ON u.id = o.registered_by
             WHERE ou.user_id = ?",
            user.0
        )
        .fetch_all(self.db.read())
        .await?;
        let mut organisations = rows
            .into_iter()
            .map(Organisation::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        organisations.sort_by(|a, b| {
            swedish(&a.name, &b.name)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.as_str().cmp(b.id.as_str()))
        });
        Ok(organisations)
    }

    /// Ett företag som användaren är kopplad till. `None` om det inte finns eller om
    /// användaren inte är kopplad till det (krav F5 och S17).
    pub async fn get(
        &self,
        user: UserId,
        id: &OrganisationId,
    ) -> Result<Option<Organisation>, ReadError> {
        let id = id.as_str();
        sqlx::query_as!(
            Row,
            "SELECT o.id, o.organisationsnummer, o.name, o.registered_at, o.registered_by,
                    u.name AS registered_by_name
             FROM organisation_user AS ou
             JOIN organisation AS o ON o.id = ou.organisation_id
             JOIN user_account AS u ON u.id = o.registered_by
             WHERE ou.user_id = ? AND o.id = ?",
            user.0,
            id
        )
        .fetch_optional(self.db.read())
        .await?
        .map(Organisation::try_from)
        .transpose()
    }

    /// Felet för ett nummer som redan är registrerat. Namnet lämnas bara ut till en
    /// användare som är kopplad till företaget (krav W32).
    async fn taken(
        &self,
        user: UserId,
        number: &Organisationsnummer,
    ) -> Result<Option<NumberProblem>, ReadError> {
        let digits = number.digits();
        let Some(row) = sqlx::query!(
            r#"SELECT o.id, o.name,
                      EXISTS (SELECT 1 FROM organisation_user
                              WHERE organisation_id = o.id AND user_id = ?) AS "linked!: bool"
               FROM organisation AS o WHERE o.organisationsnummer = ?"#,
            user.0,
            digits
        )
        .fetch_optional(self.db.read())
        .await?
        else {
            return Ok(None);
        };
        Ok(Some(if row.linked {
            NumberProblem::Taken {
                id: parse_id(&row.id)?,
                name: row.name,
            }
        } else {
            NumberProblem::TakenByOther
        }))
    }

    /// Loggar ett försök med ett nummer som redan finns, utan numret (krav F8).
    fn refused(&self, user: UserId, errors: FieldErrors) -> RegisterError {
        if matches!(
            errors.number,
            Some(NumberProblem::Taken { .. } | NumberProblem::TakenByOther)
        ) {
            info!(user_id = user.0, "organisationsnumret är redan registrerat");
        }
        RegisterError::Fields(errors)
    }

    /// Ett id som inte finns i registret (krav F1).
    async fn new_id(&self) -> Result<OrganisationId, ReadError> {
        loop {
            let id = self.ids.next();
            let text = id.as_str();
            let exists = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM organisation WHERE id = ?) AS "exists!: bool""#,
                text
            )
            .fetch_one(self.db.read())
            .await?;
            if !exists {
                return Ok(id);
            }
        }
    }
}

struct Row {
    id: String,
    organisationsnummer: String,
    name: String,
    registered_at: String,
    registered_by: i64,
    registered_by_name: String,
}

impl TryFrom<Row> for Organisation {
    type Error = ReadError;

    fn try_from(row: Row) -> Result<Self, ReadError> {
        Ok(Self {
            id: parse_id(&row.id)?,
            organisationsnummer: Organisationsnummer::from_stored(row.organisationsnummer),
            name: row.name,
            registered_at: row
                .registered_at
                .parse()
                .map_err(|_| ReadError::Corrupt(format!("ogiltig tid {:?}", row.registered_at)))?,
            registered_by: UserId(row.registered_by),
            registered_by_name: row.registered_by_name,
        })
    }
}

fn parse_id(text: &str) -> Result<OrganisationId, ReadError> {
    OrganisationId::parse(text).ok_or_else(|| ReadError::Corrupt(format!("ogiltigt id {text:?}")))
}

/// Namnet utan blanksteg i början och slutet, med 1 till 200 tecken (krav F3).
fn parse_name(input: &str) -> Result<&str, NameError> {
    let name = input.trim();
    match name.chars().count() {
        0 => Err(NameError::Missing),
        1..=NAME_MAX => Ok(name),
        _ => Err(NameError::TooLong),
    }
}

/// Nu, i hela sekunder.
fn now() -> Timestamp {
    Timestamp::from_second(Timestamp::now().as_second()).expect("tiden ligger inom jiffs gränser")
}

/// Som `2026-12-21T14:32:07Z`, samma form som tiderna i 0002_login.sql.
fn db_time(time: Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Jämför namn i svensk alfabetisk ordning utan hänsyn till skiftläge, med å, ä och ö efter z
/// i den ordningen. Andra tecken sorteras efter sin kodpunkt (risk R3).
fn swedish(a: &str, b: &str) -> Ordering {
    fn key(c: char) -> u64 {
        let z = u64::from('z') * 4;
        match c {
            'å' => z + 1,
            'ä' => z + 2,
            'ö' => z + 3,
            other => u64::from(other) * 4,
        }
    }
    let keys = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .map(key)
            .collect::<Vec<_>>()
    };
    keys(a).cmp(&keys(b))
}
