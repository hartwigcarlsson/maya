//! Företagets kontoplan: kontogrupperna, kontona och händelserna för dem (spec 006).
//!
//! Tabellerna ligger i företagets fil och skapas av `org_migrations/0003_kontoplan.sql`.
//! Kontoplanen börjar som en kopia av Mayas kontoplan för aktiebolag i [`urval`].
//!
//! Varje publik funktion tar emot den inloggade användarens id och företagets id och slår upp
//! företaget genom kopplingen, så att ett företag som användaren inte är kopplad till ger samma
//! svar som ett som inte finns (krav J8). Varje anrop öppnar företagets fil och stänger den
//! efteråt, och varje ändring görs i en transaktion med `BEGIN IMMEDIATE` som också skriver
//! händelsen (krav H4 och J9).

pub mod konto;
pub mod urval;

#[cfg(test)]
pub(crate) mod tests;

use jiff::Timestamp;
use sqlx::{Connection, SqliteConnection};
use tracing::{error, info};

use crate::{
    Database,
    auth::{Clock, UserId},
    organisation::{LinkedFileError, Organisation, OrganisationId, Organisations},
};

pub use konto::{
    Filter, Klass, Konto, Kontogrupp, NAMN_MAX, NamnError, NummerError, kontogrupp_for, parse_namn,
    parse_nummer,
};

/// Kontoplanen skapades (krav U11 och U12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Created {
    pub antal_konton: usize,
}

/// Antalet konton per kontoklass, efter sökningen och valet av inaktiva (krav W73).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Antal {
    /// Kontoklass 1–8 på plats 0–7.
    pub per_klass: [usize; 8],
}

impl Antal {
    pub fn alla(&self) -> usize {
        self.per_klass.iter().sum()
    }

    /// Antalet i en flik.
    pub fn klass(&self, klass: Klass) -> usize {
        (1..=8u8)
            .filter(|&k| klass.contains(k))
            .map(|k| self.per_klass[usize::from(k - 1)])
            .sum()
    }
}

/// Företagets kontoplan med kontona som filtret visar (krav S33, W73 och M20).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kontoplanen {
    /// Källan, "Mayas kontoplan för aktiebolag, version 1, BAS 2026 v 1.1" (krav U11).
    pub kalla: String,
    pub urval_version: i64,
    /// Antalet konton när kontoplanen skapades.
    pub antal_fran_borjan: usize,
    /// I hela sekunder, UTC.
    pub skapad_at: Timestamp,
    /// Användarens namn när kontoplanen skapades.
    pub skapad_av: String,
    /// Alla kontogrupper, sorterade på nummer.
    pub kontogrupper: Vec<Kontogrupp>,
    /// Kontona som filtret visar, sorterade på nummer.
    pub konton: Vec<Konto>,
    /// Antalet per kontoklass, efter sökningen och valet av inaktiva.
    pub antal: Antal,
    /// Alla konton i kontoplanen, även inaktiva.
    pub totalt: usize,
    /// De inaktiva kontona bland alla.
    pub inaktiva: usize,
}

/// Företaget och dess kontoplan, `None` när företaget saknar en.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vy {
    pub organisation: Organisation,
    pub kontoplan: Option<Kontoplanen>,
}

/// Vad som hände med ett konto (krav H4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandelseTyp {
    FranUrvalet,
    Tillagt,
    NamnAndrat,
    Inaktiverat,
    Aktiverat,
    Borttaget,
}

/// Förslaget som en ändring kom från.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FranForslag {
    pub id: i64,
    /// Programmets namn när förslaget skapades, `None` utan namn.
    pub program: Option<String>,
}

/// En händelse för ett konto (krav H4 och W76).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handelse {
    pub typ: HandelseTyp,
    pub namn_fore: Option<String>,
    pub namn_efter: Option<String>,
    /// I hela sekunder, UTC.
    pub at: Timestamp,
    /// Användarens namn vid tillfället.
    pub user_name: String,
    pub forslag: Option<FranForslag>,
}

/// Ett konto med sin kontogrupp och historik, den senaste händelsen först (krav W76).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KontoVy {
    pub organisation: Organisation,
    pub konto: Konto,
    pub kontogrupp: Kontogrupp,
    pub historik: Vec<Handelse>,
}

/// Det som användaren har fyllt i för ett nytt konto (krav J4 och W75).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NyttKonto {
    pub nummer: String,
    pub namn: String,
}

/// Felen i formuläret för ett nytt konto. Båda fälten kontrolleras på en gång.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NyttKontoErrors {
    pub nummer: Option<NummerError>,
    pub namn: Option<NamnError>,
}

impl NyttKontoErrors {
    pub fn is_empty(&self) -> bool {
        self.nummer.is_none() && self.namn.is_none()
    }
}

/// Vad en ändring av namn och läge gav (krav J5, J6 och J9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Andrat {
    /// Kontot har redan namnet och läget, och ingen händelse är skriven.
    Unchanged(Konto),
    Changed {
        konto: Konto,
        /// Namnet före, när namnet ändrades.
        namn_fore: Option<String>,
        /// Läget ändrades.
        aktiv_andrat: bool,
    },
}

/// Varför något inte gick.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Företaget finns inte, eller så är användaren inte kopplad till det (krav J8).
    #[error("företaget finns inte eller är inte användarens")]
    NotFound,
    #[error("företaget har ingen kontoplan")]
    NoKontoplan,
    /// Företaget har redan en kontoplan (krav U12).
    #[error("företaget har redan en kontoplan")]
    AlreadyExists,
    #[error("fälten går inte att använda: {0:?}")]
    Fields(NyttKontoErrors),
    #[error("namnet går inte att använda: {0:?}")]
    Namn(NamnError),
    /// Kontot finns inte, eller inte längre (krav J9).
    #[error("kontot finns inte")]
    Gone,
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

/// Kontoplanen för användarens företag.
#[derive(Clone, Debug)]
pub struct Kontoplan {
    db: Database,
    organisations: Organisations,
    clock: Clock,
}

impl Kontoplan {
    pub fn new(db: &Database, clock: Clock) -> Self {
        Self {
            db: db.clone(),
            organisations: Organisations::new(db),
            clock,
        }
    }

    /// Skapar kontoplanen från urvalet, med en händelse för kontoplanen och en per konto, i en
    /// transaktion (krav U1, U2, U10, U11, U12 och H4).
    pub async fn create(&self, user: UserId, id: &OrganisationId) -> Result<Created, Error> {
        let user_name = self.user_name(user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            if has_kontoplan(&mut tx).await? {
                return Err(Error::AlreadyExists);
            }
            let urval = urval::urval();
            let at = db_time(self.clock.now_seconds());
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id: None,
            };
            sqlx::query(
                "INSERT INTO kontoplan (id, kalla, urval_version, antal_konton, at, user_id,
                                        user_name)
                 VALUES (1, ?, ?, ?, ?, ?, ?)",
            )
            .bind(urval::KALLA)
            .bind(urval::VERSION)
            .bind(i64::try_from(urval.konton.len()).expect("130 konton"))
            .bind(&at)
            .bind(user.0)
            .bind(&user_name)
            .execute(&mut *tx)
            .await?;
            for grupp in &urval.kontogrupper {
                sqlx::query("INSERT INTO kontogrupp (nummer, namn) VALUES (?, ?)")
                    .bind(grupp.nummer)
                    .bind(grupp.namn)
                    .execute(&mut *tx)
                    .await?;
            }
            insert_event(&mut tx, &Rad::new("kontoplan_skapad"), &utfor).await?;
            for konto in &urval.konton {
                sqlx::query(
                    "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
                     VALUES (?, ?, 1, ?, 1)",
                )
                .bind(konto.nummer)
                .bind(konto.namn)
                .bind(konto.kontogrupp)
                .execute(&mut *tx)
                .await?;
                let rad = Rad {
                    nummer: Some(konto.nummer),
                    namn_efter: Some(konto.namn),
                    kontogrupp: Some(konto.kontogrupp),
                    fran_urvalet: Some(true),
                    aktiv: Some(true),
                    ..Rad::new("fran_urvalet")
                };
                insert_event(&mut tx, &rad, &utfor).await?;
            }
            tx.commit().await?;
            Ok(Created {
                antal_konton: urval.konton.len(),
            })
        }
        .await;
        close(conn).await;
        let created = result?;
        info!(
            user_id = user.0,
            organisation_id = %id,
            typ = "kontoplan_skapad",
            antal_konton = created.antal_konton,
            "kontoplanen är skapad"
        );
        Ok(created)
    }

    /// Kontoplanen med kontona som filtret visar (krav S33, W73 och M19). Sökningen görs här och
    /// inte i SQL, se [`konto::matches`].
    pub async fn read(
        &self,
        user: UserId,
        id: &OrganisationId,
        filter: &Filter,
    ) -> Result<Vy, Error> {
        let (organisation, mut conn) = self.open(user, id).await?;
        let result = read(&mut conn, filter).await;
        close(conn).await;
        Ok(Vy {
            organisation,
            kontoplan: result?,
        })
    }

    /// Ett konto med kontogrupp och historik, den senaste händelsen först (krav W76).
    pub async fn konto(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: u16,
    ) -> Result<KontoVy, Error> {
        let (organisation, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin().await?;
            if !has_kontoplan(&mut tx).await? {
                return Err(Error::NoKontoplan);
            }
            let konto = find(&mut tx, nummer).await?.ok_or(Error::Gone)?;
            let kontogrupp = kontogrupp(&mut tx, konto.kontogrupp).await?;
            let historik = historik(&mut tx, nummer).await?;
            tx.commit().await?;
            Ok((konto, kontogrupp, historik))
        }
        .await;
        close(conn).await;
        let (konto, kontogrupp, historik) = result?;
        Ok(KontoVy {
            organisation,
            konto,
            kontogrupp,
            historik,
        })
    }

    /// Lägger till ett eget konto i den kontogrupp som numret hör till (krav J1–J4). Numret och
    /// namnet kontrolleras på en gång.
    pub async fn add(
        &self,
        user: UserId,
        id: &OrganisationId,
        input: &NyttKonto,
    ) -> Result<Konto, Error> {
        let nummer = parse_nummer(&input.nummer);
        let namn = parse_namn(&input.namn);
        let user_name = self.user_name(user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            if !has_kontoplan(&mut tx).await? {
                return Err(Error::NoKontoplan);
            }
            let mut errors = NyttKontoErrors {
                nummer: nummer.as_ref().err().cloned(),
                namn: namn.as_ref().err().copied(),
            };
            if let Ok(nummer) = nummer
                && let Some(befintligt) = find(&mut tx, nummer).await?
            {
                errors.nummer = Some(if befintligt.aktiv {
                    NummerError::Exists {
                        namn: befintligt.namn,
                    }
                } else {
                    NummerError::ExistsInactive {
                        namn: befintligt.namn,
                    }
                });
            }
            let (Ok(nummer), Ok(namn), true) = (nummer, namn, errors.is_empty()) else {
                return Err(Error::Fields(errors));
            };
            let at = db_time(self.clock.now_seconds());
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id: None,
            };
            let konto = insert_konto(&mut tx, nummer, &namn, true, false, &utfor).await?;
            tx.commit().await?;
            Ok(konto)
        }
        .await;
        close(conn).await;
        let konto = result?;
        log(user, id, "tillagt", konto.nummer);
        Ok(konto)
    }

    /// Ger kontot namnet och läget, med en händelse för det som ändrades: först namnet, sedan
    /// läget. Är båda som förut skrivs ingen händelse (krav J5, J6 och J9).
    pub async fn change(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: u16,
        namn: &str,
        aktiv: bool,
    ) -> Result<Andrat, Error> {
        let user_name = self.user_name(user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            if !has_kontoplan(&mut tx).await? {
                return Err(Error::NoKontoplan);
            }
            let mut konto = find(&mut tx, nummer).await?.ok_or(Error::Gone)?;
            let namn = parse_namn(namn).map_err(Error::Namn)?;
            if namn == konto.namn && aktiv == konto.aktiv {
                return Ok(Andrat::Unchanged(konto));
            }
            let at = db_time(self.clock.now_seconds());
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id: None,
            };
            let mut namn_fore = None;
            if namn != konto.namn {
                namn_fore = Some(rename(&mut tx, &mut konto, namn, &utfor).await?);
            }
            let aktiv_andrat = aktiv != konto.aktiv;
            if aktiv_andrat {
                set_aktiv(&mut tx, &mut konto, aktiv, &utfor).await?;
            }
            tx.commit().await?;
            Ok(Andrat::Changed {
                konto,
                namn_fore,
                aktiv_andrat,
            })
        }
        .await;
        close(conn).await;
        let andrat = result?;
        if let Andrat::Changed {
            konto,
            namn_fore,
            aktiv_andrat,
        } = &andrat
        {
            if namn_fore.is_some() {
                log(user, id, "namn_andrat", konto.nummer);
            }
            if *aktiv_andrat {
                log(user, id, aktiv_typ(konto.aktiv), konto.nummer);
            }
        }
        Ok(andrat)
    }

    /// Tar bort kontot. Händelsen sparar namnet, gruppen, ursprunget och läget (krav J7 och H4).
    pub async fn remove(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: u16,
    ) -> Result<Konto, Error> {
        let user_name = self.user_name(user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            if !has_kontoplan(&mut tx).await? {
                return Err(Error::NoKontoplan);
            }
            let konto = find(&mut tx, nummer).await?.ok_or(Error::Gone)?;
            let at = db_time(self.clock.now_seconds());
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id: None,
            };
            delete(&mut tx, &konto, &utfor).await?;
            tx.commit().await?;
            Ok(konto)
        }
        .await;
        close(conn).await;
        let konto = result?;
        log(user, id, "borttaget", konto.nummer);
        Ok(konto)
    }

    /// Företaget och dess fil genom användarens koppling (krav J8).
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

    async fn user_name(&self, user: UserId) -> Result<String, Error> {
        user_name(&self.db, user).await
    }
}

/// Användarens namn just nu, som händelserna sparar (krav H4).
pub(crate) async fn user_name(db: &Database, user: UserId) -> Result<String, Error> {
    sqlx::query_scalar!("SELECT name FROM user_account WHERE id = ?", user.0)
        .fetch_optional(db.read())
        .await?
        .ok_or(Error::NotFound)
}

/// Loggar en ändring med användarens id, företagets id, typen och kontots nummer (krav H6).
/// Namnen loggas inte.
fn log(user: UserId, id: &OrganisationId, typ: &str, nummer: u16) {
    info!(
        user_id = user.0,
        organisation_id = %id,
        typ,
        nummer,
        "kontot är ändrat"
    );
}

/// Som [`log`], för en ändring som ett förslag ger, med förslagets id (krav H6).
pub(crate) fn log_forslag(
    user: UserId,
    id: &OrganisationId,
    typ: &str,
    nummer: u16,
    forslag_id: i64,
) {
    info!(
        user_id = user.0,
        organisation_id = %id,
        typ,
        nummer,
        forslag_id,
        "kontot är ändrat"
    );
}

pub(crate) fn aktiv_typ(aktiv: bool) -> &'static str {
    if aktiv { "aktiverat" } else { "inaktiverat" }
}

/// Vem som gör en ändring och när, och förslaget som den kommer från (krav H4).
pub(crate) struct Utfor<'a> {
    pub(crate) at: &'a str,
    pub(crate) user: UserId,
    pub(crate) user_name: &'a str,
    pub(crate) forslag_id: Option<i64>,
}

/// En rad i `kontohandelse` utan vem och när. Kolumnerna för varje typ står i migrationen.
struct Rad<'a> {
    typ: &'static str,
    nummer: Option<u16>,
    namn_fore: Option<&'a str>,
    namn_efter: Option<&'a str>,
    kontogrupp: Option<u8>,
    fran_urvalet: Option<bool>,
    aktiv: Option<bool>,
}

impl Rad<'_> {
    fn new(typ: &'static str) -> Self {
        Self {
            typ,
            nummer: None,
            namn_fore: None,
            namn_efter: None,
            kontogrupp: None,
            fran_urvalet: None,
            aktiv: None,
        }
    }
}

/// Händelsen för ett förslag: skapat, godkänt, avvisat eller ångrat, med förslagets id i `utfor`
/// och inget kontonummer (krav H4).
pub(crate) async fn insert_forslag_event(
    conn: &mut SqliteConnection,
    typ: &'static str,
    utfor: &Utfor<'_>,
) -> Result<(), Error> {
    debug_assert!(utfor.forslag_id.is_some());
    insert_event(conn, &Rad::new(typ), utfor).await
}

async fn insert_event(
    conn: &mut SqliteConnection,
    rad: &Rad<'_>,
    utfor: &Utfor<'_>,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO kontohandelse (typ, nummer, namn_fore, namn_efter, kontogrupp, fran_urvalet,
                                    aktiv, forslag_id, at, user_id, user_name)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(rad.typ)
    .bind(rad.nummer)
    .bind(rad.namn_fore)
    .bind(rad.namn_efter)
    .bind(rad.kontogrupp)
    .bind(rad.fran_urvalet.map(i64::from))
    .bind(rad.aktiv.map(i64::from))
    .bind(utfor.forslag_id)
    .bind(utfor.at)
    .bind(utfor.user.0)
    .bind(utfor.user_name)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn has_kontoplan(conn: &mut SqliteConnection) -> Result<bool, Error> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM kontoplan)")
            .fetch_one(conn)
            .await?,
    )
}

/// Nummer, namn, läge, grupp, ursprung och namnet i händelsen "konto från urvalet".
type KontoRow = (i64, String, i64, i64, i64, Option<String>);

const KONTO_SELECT: &str =
    "SELECT k.nummer, k.namn, k.aktiv, k.kontogrupp, k.fran_urvalet, h.namn_efter
     FROM konto AS k
     LEFT JOIN kontohandelse AS h
            ON h.typ = 'fran_urvalet' AND h.nummer = k.nummer AND k.fran_urvalet = 1";

fn konto_from_row(
    (nummer, namn, aktiv, kontogrupp, fran_urvalet, bas_namn): KontoRow,
) -> Result<Konto, Error> {
    let corrupt = || Error::Corrupt(format!("ett ogiltigt konto {nummer}"));
    Ok(Konto {
        nummer: u16::try_from(nummer).map_err(|_| corrupt())?,
        bas_namn: bas_namn.filter(|bas_namn| *bas_namn != namn),
        namn,
        aktiv: aktiv == 1,
        kontogrupp: u8::try_from(kontogrupp).map_err(|_| corrupt())?,
        fran_urvalet: fran_urvalet == 1,
    })
}

/// Kontot med numret, om det finns.
pub(crate) async fn find(conn: &mut SqliteConnection, nummer: u16) -> Result<Option<Konto>, Error> {
    let row: Option<KontoRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{KONTO_SELECT} WHERE k.nummer = ?"
    )))
    .bind(nummer)
    .fetch_optional(conn)
    .await?;
    row.map(konto_from_row).transpose()
}

async fn kontogrupp(conn: &mut SqliteConnection, nummer: u8) -> Result<Kontogrupp, Error> {
    let namn: String = sqlx::query_scalar("SELECT namn FROM kontogrupp WHERE nummer = ?")
        .bind(nummer)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| Error::Corrupt(format!("ingen kontogrupp {nummer}")))?;
    Ok(Kontogrupp { nummer, namn })
}

pub(crate) async fn kontogrupper(conn: &mut SqliteConnection) -> Result<Vec<Kontogrupp>, Error> {
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT nummer, namn FROM kontogrupp ORDER BY nummer")
            .fetch_all(conn)
            .await?;
    rows.into_iter()
        .map(|(nummer, namn)| {
            Ok(Kontogrupp {
                nummer: u8::try_from(nummer)
                    .map_err(|_| Error::Corrupt(format!("en ogiltig kontogrupp {nummer}")))?,
                namn,
            })
        })
        .collect()
}

/// Lägger till kontot i den kontogrupp som numret hör till (krav J4), med händelsen "tillagt".
pub(crate) async fn insert_konto(
    conn: &mut SqliteConnection,
    nummer: u16,
    namn: &str,
    aktiv: bool,
    fran_urvalet: bool,
    utfor: &Utfor<'_>,
) -> Result<Konto, Error> {
    let kontogrupp: i64 = sqlx::query_scalar(
        "SELECT nummer FROM kontogrupp WHERE nummer <= ? ORDER BY nummer DESC LIMIT 1",
    )
    .bind(nummer / 100)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| Error::Corrupt(format!("ingen kontogrupp för {nummer}")))?;
    let kontogrupp = u8::try_from(kontogrupp)
        .map_err(|_| Error::Corrupt(format!("en ogiltig kontogrupp {kontogrupp}")))?;
    sqlx::query(
        "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(nummer)
    .bind(namn)
    .bind(i64::from(aktiv))
    .bind(kontogrupp)
    .bind(i64::from(fran_urvalet))
    .execute(&mut *conn)
    .await?;
    let rad = Rad {
        nummer: Some(nummer),
        namn_efter: Some(namn),
        kontogrupp: Some(kontogrupp),
        fran_urvalet: Some(fran_urvalet),
        aktiv: Some(aktiv),
        ..Rad::new("tillagt")
    };
    insert_event(&mut *conn, &rad, utfor).await?;
    // Läses på nytt, så att ett konto som läggs tillbaka får namnet i BAS 2026.
    find(conn, nummer)
        .await?
        .ok_or_else(|| Error::Corrupt(format!("kontot {nummer} saknas")))
}

/// Byter namn på kontot och svarar med namnet före (krav J5).
pub(crate) async fn rename(
    conn: &mut SqliteConnection,
    konto: &mut Konto,
    namn: String,
    utfor: &Utfor<'_>,
) -> Result<String, Error> {
    sqlx::query("UPDATE konto SET namn = ? WHERE nummer = ?")
        .bind(&namn)
        .bind(konto.nummer)
        .execute(&mut *conn)
        .await?;
    let rad = Rad {
        nummer: Some(konto.nummer),
        namn_fore: Some(&konto.namn),
        namn_efter: Some(&namn),
        ..Rad::new("namn_andrat")
    };
    insert_event(conn, &rad, utfor).await?;
    let namn_fore = std::mem::replace(&mut konto.namn, namn);
    // Namnet i BAS 2026 visas bara när kontot har ett annat namn.
    if konto.fran_urvalet && konto.bas_namn.is_none() {
        konto.bas_namn = Some(namn_fore.clone());
    } else if konto.bas_namn.as_deref() == Some(konto.namn.as_str()) {
        konto.bas_namn = None;
    }
    Ok(namn_fore)
}

/// Inaktiverar eller aktiverar kontot (krav J6).
pub(crate) async fn set_aktiv(
    conn: &mut SqliteConnection,
    konto: &mut Konto,
    aktiv: bool,
    utfor: &Utfor<'_>,
) -> Result<(), Error> {
    sqlx::query("UPDATE konto SET aktiv = ? WHERE nummer = ?")
        .bind(i64::from(aktiv))
        .bind(konto.nummer)
        .execute(&mut *conn)
        .await?;
    let rad = Rad {
        nummer: Some(konto.nummer),
        ..Rad::new(aktiv_typ(aktiv))
    };
    insert_event(conn, &rad, utfor).await?;
    konto.aktiv = aktiv;
    Ok(())
}

/// Tar bort kontot, med namnet, gruppen, ursprunget och läget i händelsen (krav J7).
pub(crate) async fn delete(
    conn: &mut SqliteConnection,
    konto: &Konto,
    utfor: &Utfor<'_>,
) -> Result<(), Error> {
    sqlx::query("DELETE FROM konto WHERE nummer = ?")
        .bind(konto.nummer)
        .execute(&mut *conn)
        .await?;
    let rad = Rad {
        nummer: Some(konto.nummer),
        namn_fore: Some(&konto.namn),
        kontogrupp: Some(konto.kontogrupp),
        fran_urvalet: Some(konto.fran_urvalet),
        aktiv: Some(konto.aktiv),
        ..Rad::new("borttaget")
    };
    insert_event(conn, &rad, utfor).await
}

/// Alla konton, sorterade på nummer.
pub(crate) async fn konton(conn: &mut SqliteConnection) -> Result<Vec<Konto>, Error> {
    let rows: Vec<KontoRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{KONTO_SELECT} ORDER BY k.nummer"
    )))
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(konto_from_row).collect()
}

/// Källan, versionen, antalet, tiden och namnet i raden i `kontoplan`.
type KontoplanRow = (String, i64, i64, String, String);

/// Kontoplanen med filtret, eller `None` när företaget saknar en.
async fn read(conn: &mut SqliteConnection, filter: &Filter) -> Result<Option<Kontoplanen>, Error> {
    let mut tx = conn.begin().await?;
    let row: Option<KontoplanRow> = sqlx::query_as(
        "SELECT kalla, urval_version, antal_konton, at, user_name FROM kontoplan WHERE id = 1",
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some((kalla, urval_version, antal_fran_borjan, at, skapad_av)) = row else {
        return Ok(None);
    };
    let kontogrupper = kontogrupper(&mut tx).await?;
    let alla = konton(&mut tx).await?;
    tx.commit().await?;

    let totalt = alla.len();
    let inaktiva = alla.iter().filter(|konto| !konto.aktiv).count();
    let sok = filter.sok.trim().to_lowercase();
    let mut antal = Antal::default();
    let mut konton = Vec::new();
    for konto in alla {
        if !(filter.inaktiva || konto.aktiv) || !konto::matches(&sok, &konto) {
            continue;
        }
        let klass = konto.klass();
        if let Some(count) = antal.per_klass.get_mut(usize::from(klass).wrapping_sub(1)) {
            *count += 1;
        }
        if filter.klass.contains(klass) {
            konton.push(konto);
        }
    }
    Ok(Some(Kontoplanen {
        kalla,
        urval_version,
        antal_fran_borjan: usize::try_from(antal_fran_borjan)
            .map_err(|_| Error::Corrupt(format!("antalet konton {antal_fran_borjan}")))?,
        skapad_at: parse_time(&at)?,
        skapad_av,
        kontogrupper,
        konton,
        antal,
        totalt,
        inaktiva,
    }))
}

/// Typ, namnet före och efter, tid, användarens namn, förslagets id och programmets namn.
type HandelseRow = (
    String,
    Option<String>,
    Option<String>,
    String,
    String,
    Option<i64>,
    Option<String>,
);

/// Kontots händelser med den senaste först (krav H4 och W76).
async fn historik(conn: &mut SqliteConnection, nummer: u16) -> Result<Vec<Handelse>, Error> {
    let rows: Vec<HandelseRow> = sqlx::query_as(
        "SELECT h.typ, h.namn_fore, h.namn_efter, h.at, h.user_name, h.forslag_id, f.client_name
         FROM kontohandelse AS h
         LEFT JOIN forslag AS f ON f.id = h.forslag_id
         WHERE h.nummer = ?
         ORDER BY h.id DESC",
    )
    .bind(nummer)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(
            |(typ, namn_fore, namn_efter, at, user_name, forslag_id, program)| {
                let typ = match typ.as_str() {
                    "fran_urvalet" => HandelseTyp::FranUrvalet,
                    "tillagt" => HandelseTyp::Tillagt,
                    "namn_andrat" => HandelseTyp::NamnAndrat,
                    "inaktiverat" => HandelseTyp::Inaktiverat,
                    "aktiverat" => HandelseTyp::Aktiverat,
                    "borttaget" => HandelseTyp::Borttaget,
                    _ => return Err(Error::Corrupt(format!("en okänd händelse {typ:?}"))),
                };
                Ok(Handelse {
                    typ,
                    namn_fore,
                    namn_efter,
                    at: parse_time(&at)?,
                    user_name,
                    forslag: forslag_id.map(|id| FranForslag { id, program }),
                })
            },
        )
        .collect()
}

pub(crate) fn parse_time(at: &str) -> Result<Timestamp, Error> {
    at.parse()
        .map_err(|_| Error::Corrupt(format!("en ogiltig tid {at:?}")))
}

/// Stänger filen, så att `-wal` och `-shm` tas bort (krav D24 i spec 005). Ett fel här ändrar
/// inte svaret, eftersom transaktionen redan är klar, men loggas.
pub(crate) async fn close(conn: SqliteConnection) {
    if let Err(error) = conn.close().await {
        error!("företagets fil gick inte att stänga: {error}");
    }
}

/// Som `2026-12-23T12:00:00Z`, samma form som i systemdatabasen (krav D21 i spec 005).
pub(crate) fn db_time(time: Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}
