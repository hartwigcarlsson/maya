//! Företagsform och räkenskapsår i företagets fil (spec 005).
//!
//! Varje publik funktion tar emot den inloggade användarens id och företagets id och slår upp
//! företaget genom kopplingen, så att ett företag som användaren inte är kopplad till ger samma
//! svar som ett som inte finns (krav Y11). Varje anrop öppnar företagets fil och stänger den
//! efteråt (krav D24), och varje ändring görs i en transaktion med `BEGIN IMMEDIATE` som också
//! skriver händelsen (krav H1 och Y12).

pub mod foretagsform;
pub mod period;

#[cfg(test)]
mod tests;

use jiff::{Timestamp, civil::Date};
use sqlx::{Connection, SqliteConnection};
use tracing::{error, info};

use crate::{
    Database,
    auth::{Clock, UserId},
    organisation::{LinkedFileError, Organisation, OrganisationId, Organisations},
};

pub use foretagsform::{Foretagsform, Form, Question};
pub use period::{DateError, EndError, Period, PeriodErrors, StartError};

/// Ett räkenskapsår i företagets fil.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ar {
    pub period: Period,
    /// Företagets första räkenskapsår (BFL 3 kap. 3 §).
    pub forsta: bool,
    pub stangt: Option<Stangt>,
}

/// När och av vem ett år stängdes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stangt {
    /// I hela sekunder, UTC.
    pub at: Timestamp,
    /// Användarens namn när året stängdes (krav H1).
    pub by_name: String,
}

/// Läget för ett öppet år i förhållande till i dag (krav W57).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lage {
    HarInteBorjat,
    Pagar,
    HarTagitSlut,
}

impl Ar {
    pub fn lage(&self, today: Date) -> Lage {
        if self.period.start > today {
            Lage::HarInteBorjat
        } else if self.period.slut < today {
            Lage::HarTagitSlut
        } else {
            Lage::Pagar
        }
    }
}

/// Företagets form och räkenskapsår, med det senaste året först.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Oversikt {
    pub organisation: Organisation,
    pub foretagsform: Option<Foretagsform>,
    pub ar: Vec<Ar>,
    /// Dagens datum i svensk tid, som reglerna räknas mot.
    pub today: Date,
}

/// Vad som går att göra med ett år, enligt reglerna i Y7, Y10 och L1.
impl Oversikt {
    /// Det senaste året.
    pub fn senaste(&self) -> Option<&Ar> {
        self.ar.first()
    }

    /// Nästa år, om det går att lägga till nu (krav Y7).
    pub fn nasta(&self) -> Result<Period, NastaError> {
        let senaste = self.senaste().ok_or(NastaError::NoYear)?;
        if senaste.period.start > self.today {
            return Err(NastaError::NotYet {
                start: senaste.period.start,
            });
        }
        Ok(period::next_year(senaste.period))
    }

    /// Om året får stängas nu (krav L1).
    pub fn can_close(&self, ar: &Ar) -> Result<(), StangError> {
        can_close(&self.ar, ar, self.today)
    }

    /// Om året får tas bort: det senaste, när det är öppet (krav Y10).
    pub fn can_remove(&self, ar: &Ar) -> bool {
        can_remove(&self.ar, ar)
    }

    /// Företagets räkenskapsår som text, enligt Y13. `None` utan år.
    pub fn describe(&self) -> Option<String> {
        self.senaste().map(|ar| period::describe(ar.period))
    }
}

/// Om `ar` bland `years` får stängas `today`: det är öppet, har tagit slut och alla tidigare år
/// är stängda (krav L1).
fn can_close(years: &[Ar], ar: &Ar, today: Date) -> Result<(), StangError> {
    if ar.stangt.is_some() {
        return Err(StangError::AlreadyClosed);
    }
    if ar.period.slut >= today {
        return Err(StangError::NotEnded);
    }
    let older_open = years
        .iter()
        .any(|other| other.period.start < ar.period.start && other.stangt.is_none());
    if older_open {
        return Err(StangError::OlderOpen);
    }
    Ok(())
}

/// Om `ar` är det senaste av `years`, som börjar med det senaste, och öppet (krav Y10).
fn can_remove(years: &[Ar], ar: &Ar) -> bool {
    ar.stangt.is_none()
        && years
            .first()
            .is_some_and(|senaste| senaste.period == ar.period)
}

/// Varför nästa år inte går att lägga till.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NastaError {
    NoYear,
    /// Det senaste året har inte börjat. Det går att lägga till nästa från `start`.
    NotYet {
        start: Date,
    },
}

/// Varför ett år inte går att stänga.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StangError {
    AlreadyClosed,
    NotEnded,
    OlderOpen,
}

/// Det som användaren har fyllt i för det första året (krav E2 och W59).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForstaAr {
    /// Formens värde, till exempel `aktiebolag`. Tomt när ingen form är vald.
    pub form: String,
    pub svar: Option<bool>,
    /// Kryssrutan "Det här är företagets första räkenskapsår".
    pub forsta: bool,
    pub start: String,
    pub slut: String,
}

/// Felen i formuläret för det första året. Alla fält kontrolleras på en gång (krav W61).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ForstaArErrors {
    /// Ingen form är vald.
    pub form: bool,
    /// Formen har frågan, och den är inte besvarad.
    pub svar: bool,
    pub period: PeriodErrors,
}

impl ForstaArErrors {
    pub fn is_empty(&self) -> bool {
        !self.form && !self.svar && self.period == PeriodErrors::default()
    }
}

/// Varför en ändring inte gick.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Företaget finns inte, eller så är användaren inte kopplad till det (krav Y11).
    #[error("företaget finns inte eller är inte användarens")]
    NotFound,
    #[error("fälten går inte att använda: {0:?}")]
    Fields(ForstaArErrors),
    /// Företaget har redan ett räkenskapsår, så formuläret för det första gäller inte.
    #[error("företaget har redan ett räkenskapsår")]
    AlreadyHasYear,
    #[error("nästa år går inte att lägga till: {0:?}")]
    Nasta(NastaError),
    /// Året efter det som webbläsaren visade som det senaste finns redan (krav W62).
    #[error("räkenskapsåret fanns redan")]
    AlreadyExists,
    /// Året som webbläsaren skickade finns inte, eller är inte längre det som avses.
    #[error("något har ändrats sedan sidan öppnades")]
    Changed,
    #[error("året går inte att stänga: {0:?}")]
    Stang(StangError),
    #[error("året går inte att ta bort")]
    NotRemovable,
    #[error("företagets fil: {0}")]
    File(String),
    #[error("företagets fil innehåller {0}")]
    Corrupt(String),
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::File(error.to_string())
    }
}

impl From<LinkedFileError> for Error {
    fn from(error: LinkedFileError) -> Self {
        Self::File(error.to_string())
    }
}

/// Företagsform och räkenskapsår för användarens företag.
#[derive(Clone, Debug)]
pub struct Rakenskapsar {
    db: Database,
    organisations: Organisations,
    clock: Clock,
}

impl Rakenskapsar {
    pub fn new(db: &Database, clock: Clock) -> Self {
        Self {
            db: db.clone(),
            organisations: Organisations::new(db),
            clock,
        }
    }

    /// Dagens datum i svensk tid.
    pub fn today(&self) -> Date {
        self.clock.today()
    }

    /// Företagets form och år (krav W56, W57 och M16).
    pub async fn oversikt(&self, user: UserId, id: &OrganisationId) -> Result<Oversikt, Error> {
        let (organisation, mut conn) = self.open(user, id).await?;
        let result = read(&mut conn).await;
        close(conn).await;
        let (foretagsform, ar) = result?;
        Ok(Oversikt {
            organisation,
            foretagsform,
            ar,
            today: self.today(),
        })
    }

    /// Lägger till det första räkenskapsåret med företagsformen i en transaktion (krav E2, E6,
    /// Y4 och Y5). Svarar med året.
    pub async fn add_first(
        &self,
        user: UserId,
        id: &OrganisationId,
        input: &ForstaAr,
    ) -> Result<Period, Error> {
        let (foretagsform, period) = check_first(input, self.today()).map_err(Error::Fields)?;
        let name = self.user_name(user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            let has_year: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM rakenskapsar)")
                .fetch_one(&mut *tx)
                .await?;
            if has_year {
                return Err(Error::AlreadyHasYear);
            }
            let at = db_time(self.clock.now_seconds());
            let svar = foretagsform.svar.map(i64::from);
            let kalenderar = i64::from(foretagsform.kalenderar());
            // Raden finns kvar om det enda året har tagits bort, och ersätts då (krav E6).
            sqlx::query(
                "INSERT INTO foretagsform (id, form, svar, kalenderar) VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT (id) DO UPDATE SET form = ?1, svar = ?2, kalenderar = ?3",
            )
            .bind(foretagsform.form.as_str())
            .bind(svar)
            .bind(kalenderar)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO handelse (kind, form, svar, at, user_id, user_name)
                 VALUES ('foretagsform', ?, ?, ?, ?, ?)",
            )
            .bind(foretagsform.form.as_str())
            .bind(svar)
            .bind(&at)
            .bind(user.0)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
            insert_year(&mut tx, period, input.forsta, &at, user, &name).await?;
            tx.commit().await?;
            Ok::<_, Error>(())
        }
        .await;
        close(conn).await;
        result?;
        info!(
            user_id = user.0,
            organisation_id = %id,
            start = %period.start,
            slut = %period.slut,
            "räkenskapsåret är tillagt"
        );
        Ok(period)
    }

    /// Lägger till året efter det senaste (krav Y6, Y7 och S26). `senaste_start` är starten på
    /// det senaste år som webbläsaren visar. Är det fortfarande det senaste läggs nästa år till.
    /// Har just året efter det lagts till sedan dess blir svaret `AlreadyExists`, annars
    /// `Changed`.
    pub async fn add_next(
        &self,
        user: UserId,
        id: &OrganisationId,
        senaste_start: Date,
    ) -> Result<Period, Error> {
        let name = self.user_name(user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let today = self.today();
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            let years = read_years(&mut tx).await?;
            let Some(senaste) = years.first() else {
                return Err(Error::Changed);
            };
            if senaste.period.start != senaste_start {
                let added = years.get(1).is_some_and(|previous| {
                    previous.period.start == senaste_start
                        && period::next_year(previous.period) == senaste.period
                });
                return Err(if added {
                    Error::AlreadyExists
                } else {
                    Error::Changed
                });
            }
            if senaste.period.start > today {
                return Err(Error::Nasta(NastaError::NotYet {
                    start: senaste.period.start,
                }));
            }
            let next = period::next_year(senaste.period);
            let at = db_time(self.clock.now_seconds());
            insert_year(&mut tx, next, false, &at, user, &name).await?;
            tx.commit().await?;
            Ok::<_, Error>(next)
        }
        .await;
        close(conn).await;
        let next = result?;
        info!(
            user_id = user.0,
            organisation_id = %id,
            start = %next.start,
            slut = %next.slut,
            "nästa räkenskapsår är tillagt"
        );
        Ok(next)
    }

    /// Stänger året som börjar `start` (krav L1, L2 och L4).
    pub async fn close(
        &self,
        user: UserId,
        id: &OrganisationId,
        start: Date,
    ) -> Result<Period, Error> {
        let name = self.user_name(user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let today = self.today();
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            let years = read_years(&mut tx).await?;
            let ar = years
                .iter()
                .find(|ar| ar.period.start == start)
                .ok_or(Error::Changed)?;
            can_close(&years, ar, today).map_err(Error::Stang)?;
            let at = db_time(self.clock.now_seconds());
            sqlx::query("UPDATE rakenskapsar SET stangt_at = ? WHERE start = ?")
                .bind(&at)
                .bind(start.to_string())
                .execute(&mut *tx)
                .await?;
            insert_event(&mut tx, "stangt", ar.period, ar.forsta, &at, user, &name).await?;
            let period = ar.period;
            tx.commit().await?;
            Ok::<_, Error>(period)
        }
        .await;
        close(conn).await;
        let period = result?;
        info!(
            user_id = user.0,
            organisation_id = %id,
            start = %period.start,
            slut = %period.slut,
            "räkenskapsåret är stängt"
        );
        Ok(period)
    }

    /// Tar bort året som börjar `start`, om det är det senaste och öppet (krav Y10).
    pub async fn remove(
        &self,
        user: UserId,
        id: &OrganisationId,
        start: Date,
    ) -> Result<Period, Error> {
        let name = self.user_name(user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            let years = read_years(&mut tx).await?;
            let ar = years
                .iter()
                .find(|ar| ar.period.start == start)
                .ok_or(Error::Changed)?;
            if !can_remove(&years, ar) {
                return Err(Error::NotRemovable);
            }
            let at = db_time(self.clock.now_seconds());
            sqlx::query("DELETE FROM rakenskapsar WHERE start = ?")
                .bind(start.to_string())
                .execute(&mut *tx)
                .await?;
            insert_event(&mut tx, "borttaget", ar.period, ar.forsta, &at, user, &name).await?;
            let period = ar.period;
            tx.commit().await?;
            Ok::<_, Error>(period)
        }
        .await;
        close(conn).await;
        let period = result?;
        info!(
            user_id = user.0,
            organisation_id = %id,
            start = %period.start,
            slut = %period.slut,
            "räkenskapsåret är borttaget"
        );
        Ok(period)
    }

    /// Företaget och dess fil genom användarens koppling.
    async fn open(
        &self,
        user: UserId,
        id: &OrganisationId,
    ) -> Result<(Organisation, SqliteConnection), Error> {
        self.organisations
            .open_linked_file(user, id)
            .await?
            .ok_or(Error::NotFound)
    }

    /// Användarens namn just nu, som händelserna sparar (krav H1).
    async fn user_name(&self, user: UserId) -> Result<String, Error> {
        sqlx::query_scalar!("SELECT name FROM user_account WHERE id = ?", user.0)
            .fetch_optional(self.db.read())
            .await?
            .ok_or(Error::NotFound)
    }
}

/// Kontrollerar formuläret för det första året (krav E2–E5, Y2–Y5 och W61).
fn check_first(input: &ForstaAr, today: Date) -> Result<(Foretagsform, Period), ForstaArErrors> {
    let form = Form::parse(input.form.trim());
    let mut errors = ForstaArErrors {
        form: form.is_none(),
        ..ForstaArErrors::default()
    };
    let foretagsform = form.map(|form| Foretagsform::new(form, input.svar));
    if let Some(foretagsform) = foretagsform
        && foretagsform.form.question().is_some()
        && foretagsform.svar.is_none()
    {
        errors.svar = true;
    }
    let kalenderar = foretagsform.is_some_and(Foretagsform::kalenderar);
    let period = period::first_year(&input.start, &input.slut, input.forsta, kalenderar, today);
    if let Err(period) = period {
        errors.period = period;
    }
    match (foretagsform, period, errors.is_empty()) {
        (Some(foretagsform), Ok(period), true) => Ok((foretagsform, period)),
        _ => Err(errors),
    }
}

async fn insert_year(
    conn: &mut SqliteConnection,
    period: Period,
    forsta: bool,
    at: &str,
    user: UserId,
    name: &str,
) -> Result<(), Error> {
    sqlx::query("INSERT INTO rakenskapsar (start, slut, forsta) VALUES (?, ?, ?)")
        .bind(period.start.to_string())
        .bind(period.slut.to_string())
        .bind(i64::from(forsta))
        .execute(&mut *conn)
        .await?;
    insert_event(conn, "skapat", period, forsta, at, user, name).await
}

async fn insert_event(
    conn: &mut SqliteConnection,
    kind: &str,
    period: Period,
    forsta: bool,
    at: &str,
    user: UserId,
    name: &str,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO handelse (kind, start, slut, forsta, at, user_id, user_name)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(kind)
    .bind(period.start.to_string())
    .bind(period.slut.to_string())
    .bind(i64::from(forsta))
    .bind(at)
    .bind(user.0)
    .bind(name)
    .execute(conn)
    .await?;
    Ok(())
}

/// Formen och åren, med det senaste året först.
async fn read(conn: &mut SqliteConnection) -> Result<(Option<Foretagsform>, Vec<Ar>), Error> {
    let row: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT form, svar FROM foretagsform WHERE id = 1")
            .fetch_optional(&mut *conn)
            .await?;
    let foretagsform = row
        .map(|(form, svar)| {
            let form = Form::parse(&form)
                .ok_or_else(|| Error::Corrupt(format!("okänd företagsform {form:?}")))?;
            Ok::<_, Error>(Foretagsform::new(form, svar.map(|svar| svar == 1)))
        })
        .transpose()?;
    Ok((foretagsform, read_years(conn).await?))
}

/// Start, slut, markeringen, när året stängdes och av vem.
type YearRow = (String, String, i64, Option<String>, Option<String>);

/// Åren med det senaste först, och för ett stängt år händelsen som stängde det.
async fn read_years(conn: &mut SqliteConnection) -> Result<Vec<Ar>, Error> {
    let rows: Vec<YearRow> = sqlx::query_as(
        "SELECT r.start, r.slut, r.forsta, r.stangt_at, h.user_name
         FROM rakenskapsar AS r
         LEFT JOIN handelse AS h ON h.kind = 'stangt' AND h.start = r.start AND h.at = r.stangt_at
         ORDER BY r.start DESC",
    )
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|(start, slut, forsta, stangt_at, by_name)| {
            let date = |text: &str| {
                text.parse::<Date>()
                    .map_err(|_| Error::Corrupt(format!("ogiltigt datum {text:?}")))
            };
            let stangt = match stangt_at {
                Some(at) => Some(Stangt {
                    at: at
                        .parse()
                        .map_err(|_| Error::Corrupt(format!("ogiltig tid {at:?}")))?,
                    by_name: by_name.ok_or_else(|| {
                        Error::Corrupt(format!("ingen händelse för stängningen av {start}"))
                    })?,
                }),
                None => None,
            };
            Ok(Ar {
                period: Period {
                    start: date(&start)?,
                    slut: date(&slut)?,
                },
                forsta: forsta == 1,
                stangt,
            })
        })
        .collect()
}

/// Stänger filen, så att `-wal` och `-shm` tas bort (krav D24). Ett fel här ändrar inte svaret,
/// eftersom transaktionen redan är klar, men loggas.
async fn close(conn: SqliteConnection) {
    if let Err(error) = conn.close().await {
        error!("företagets fil gick inte att stänga: {error}");
    }
}

/// Som `2026-12-21T14:32:07Z`, samma form som i systemdatabasen (krav D21).
fn db_time(time: Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}
