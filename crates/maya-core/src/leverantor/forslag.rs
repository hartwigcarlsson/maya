//! Förslag från AI-klienter om att registrera eller ändra en leverantör, och användarens beslut om
//! dem (krav G11–G17).
//!
//! Ett förslag gäller en leverantör. Det prövas mot registret när det skapas (krav G13) och på
//! nytt när det godkänns (krav G14). Godkänn och ångra gör ändringarna med samma funktioner som
//! webben, med förslagets id i händelsen.
//!
//! Innehållet, alltså motiveringen och raderna i `leverantorforslag_falt`, finns kvar så länge
//! leverantören finns. Det raderas när en registrering avvisas och när leverantören tas bort
//! (krav G17).
//!
//! Den som skapar ett förslag får bara veta det som [`Ogiltigt`] och [`Sparat`] säger. Ett
//! personnummer som redan finns i registret ger därför inget fel, utan ett [`Hinder`] som bara
//! användaren i webben ser (krav M35).

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use sqlx::{Connection, SqliteConnection};
use tracing::info;

use super::{
    Andrat, Andring, Betalkonto, BetalkontoErrors, BetalkontoInput, FieldErrors, HandelseTyp,
    Leverantor, Leverantorer, NyttBetalkonto, OrganisationsnummerProblem, Sort, Uppgift, Uppgifter,
    Varde, Varden,
    betalkonto::{self, NummerError},
    check_unique, diff, find, finish, har_personnummer, historik, lasta_konton, varde,
};
use crate::{
    Database,
    auth::{Clock, UserId},
    kontoplan::{Utfor, close, parse_time},
    organisation::{Organisation, OrganisationId},
};

pub use crate::forslag::{Avsandare, BESLUTADE_ANTAL, Beslut, MOTIVERING_MAX, Status, VANTAR_MAX};

/// Vad förslaget gäller (krav G11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typ {
    Registrera,
    Andra,
}

impl Typ {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Registrera => "registrera",
            Self::Andra => "andra",
        }
    }
}

/// Ett förslag som programmet vill spara (krav G12 och M32).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NyttForslag {
    pub motivering: String,
    /// Leverantören som ska ändras. `None` föreslår en ny leverantör.
    pub nummer: Option<i64>,
    /// Bara de uppgifter som programmet har skickat, som text. En tom text tömmer uppgiften.
    pub uppgifter: BTreeMap<Uppgift, String>,
    pub betalkonton: Vec<NyKontoandring>,
}

/// Vad programmet vill göra med ett betalkonto (krav M32).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NyKontoandring {
    LaggTill {
        konto: BetalkontoInput,
        /// Gör det nya betalkontot till förvalt.
        forvalt: bool,
    },
    /// Betalkontots id.
    TaBort(i64),
    /// Betalkontots id.
    GorForvalt(i64),
}

/// Ett sparat förslag, så som programmet får veta om det. Hindren hör bara till webben (krav M35).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sparat {
    pub id: i64,
    pub status: Status,
}

/// Varför motiveringen inte godtas (krav G11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotiveringFel {
    Missing,
    /// Över 2 000 tecken.
    TooLong,
}

/// Varför en ändring av ett betalkonto inte går att föreslå (krav V22–V24 och M34).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KontoFel {
    /// Fel i fälten för ett nytt betalkonto.
    Falt(BetalkontoErrors),
    /// Leverantören har inget betalkonto med id:t, eller så tas det bort i samma förslag.
    FinnsInte,
    /// Ta bort eller gör till förvalt i ett förslag om en ny leverantör.
    KraverNummer,
    /// Det förvalda tas bort, och inget annat görs till förvalt.
    Forvalt,
    /// Mer än ett betalkonto ska vara förvalt.
    FleraForvalda,
}

/// Felen i ett förslag som inte sparas (krav G13 och M34). Ett personnummer som redan finns i
/// registret står aldrig här (krav M35).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ogiltigt {
    pub motivering: Option<MotiveringFel>,
    /// Leverantören med förslagets nummer finns inte. Resten av innehållet är då inte prövat.
    pub leverantor_saknas: bool,
    /// Felen i uppgifterna. `betalkonto` används inte.
    pub uppgifter: FieldErrors,
    /// Platsen i förslagets lista från 1 och felet, i ordning.
    pub betalkonton: Vec<(usize, KontoFel)>,
    /// Allt är redan som i förslaget. Bara när inget annat är fel.
    pub andrar_inget: bool,
}

/// En rad i ett förslag (krav G12 och W102).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Forslagsandring {
    Uppgift {
        uppgift: Uppgift,
        /// Värdet när förslaget skapades.
        fore: Option<Varde>,
        efter: Option<Varde>,
        /// Leverantörens värde nu, i ett förslag som väntar.
        i_dag: Option<Varde>,
    },
    BetalkontoTillagt {
        konto: NyttBetalkonto,
        forvalt: bool,
    },
    BetalkontoBorttaget(Betalkonto),
    /// Ett annat betalkonto ska vara förvalt i stället för `fore`.
    ForvaltBetalkonto {
        fore: Betalkonto,
        efter: NyttBetalkonto,
        /// `None` när betalkontot läggs till i samma förslag.
        efter_id: Option<i64>,
    },
}

/// Varför ett förslag inte går att godkänna (krav G14 och W103).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hinder {
    /// Uppgiften har fått ett annat värde sedan förslaget skapades.
    UppgiftAndrad(Uppgift),
    /// Leverantören med numret har redan uppgiften: en annan har organisationsnumret, eller så är
    /// det ett personnummer som leverantören själv har (krav M35).
    HarRedan {
        uppgift: Uppgift,
        nummer: i64,
        namn: String,
    },
    /// Betalkontot som ska tas bort eller bli förvalt finns inte längre.
    KontoBorta(NyttBetalkonto),
    /// Leverantören har redan betalkontot som ska läggas till.
    KontoFinns(NyttBetalkonto),
    /// Ett annat betalkonto är förvalt än när förslaget skapades.
    ForvaltAndrat,
    /// Betalkontot som ska tas bort är förvalt, och leverantören har fler.
    KontoForvalt(NyttBetalkonto),
}

impl Hinder {
    /// Orsaken i kortet för förslaget (krav W103), utan punkt.
    pub fn orsak(&self) -> String {
        match self {
            Self::UppgiftAndrad(uppgift) => format!(
                "{} har ändrats sedan förslaget skapades",
                bestamd_form(*uppgift)
            ),
            Self::HarRedan { uppgift, namn, .. } => {
                format!("{namn} har redan {}", bestamd_form(*uppgift))
            }
            Self::KontoBorta(konto) => {
                format!("betalkontot {} finns inte längre", konto.beskrivning())
            }
            Self::KontoFinns(konto) => {
                format!("leverantören har redan betalkontot {}", konto.beskrivning())
            }
            Self::ForvaltAndrat => {
                "det förvalda betalkontot har ändrats sedan förslaget skapades".to_owned()
            }
            Self::KontoForvalt(konto) => format!(
                "betalkontot {} är förvalt, och leverantören har fler betalkonton",
                konto.beskrivning()
            ),
        }
    }
}

/// Varför ett godkänt förslag inte går att ångra (krav G15 och W104).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AngraHinder {
    /// Leverantören har ändrats, inaktiverats eller aktiverats efter godkännandet.
    Andrad,
    /// Ett annat förslag om leverantören väntar.
    AnnatForslag,
    /// En annan leverantör har fått organisationsnumret som skulle sättas tillbaka.
    Organisationsnummer { nummer: i64, namn: String },
    /// Leverantören är borttagen, och innehållet i förslaget är raderat.
    Borttagen,
}

impl AngraHinder {
    /// Orsaken efter "Går inte att ångra, eftersom" (krav W104), utan punkt.
    pub fn orsak(&self) -> String {
        match self {
            Self::Andrad => "leverantören har ändrats efter godkännandet".to_owned(),
            Self::AnnatForslag => "ett annat förslag om leverantören väntar".to_owned(),
            Self::Organisationsnummer { namn, .. } => {
                format!("{namn} har fått organisationsnumret")
            }
            Self::Borttagen => "leverantören är borttagen".to_owned(),
        }
    }
}

fn bestamd_form(uppgift: Uppgift) -> &'static str {
    match uppgift {
        Uppgift::Namn => "namnet",
        Uppgift::Land => "landet",
        Uppgift::Organisationsnummer => "organisationsnumret",
        Uppgift::Momsregistreringsnummer => "momsregistreringsnumret",
        Uppgift::Adress => "adressen",
        Uppgift::Postnummer => "postnumret",
        Uppgift::Ort => "orten",
        Uppgift::Epost => "e-postadressen",
        Uppgift::Betalningsvillkor => "betalningsvillkoret",
    }
}

/// Ett sparat förslag så som användaren ser det i webben (krav G11, W102 och W104).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forslaget {
    pub id: i64,
    pub typ: Typ,
    /// Leverantörsnumret. En registrering får det när den godkänns.
    pub nummer: Option<i64>,
    /// Leverantörens namn nu. `None` när leverantören inte finns.
    pub namn: Option<String>,
    /// `None` när innehållet är raderat (krav G17).
    pub motivering: Option<String>,
    pub status: Status,
    /// När förslaget skapades, i hela sekunder, UTC.
    pub at: Timestamp,
    /// Användaren vars tillgång förslaget kom genom, med namnet vid tillfället.
    pub user_id: UserId,
    pub user_name: String,
    pub grant_id: i64,
    pub client_id: String,
    /// Programmets namn när förslaget skapades, `None` för ett program utan namn.
    pub program: Option<String>,
    /// Uppgifterna först och sedan betalkontona. Tom när innehållet är raderat.
    pub andringar: Vec<Forslagsandring>,
    /// Varför förslaget inte går att godkänna nu. Bara för ett förslag som väntar.
    pub hinder: Vec<Hinder>,
    /// Godkännandet eller avvisandet.
    pub beslut: Option<Beslut>,
    pub angrat: Option<Beslut>,
    /// Varför förslaget inte går att ångra nu. Bara för ett godkänt förslag.
    pub angra_hinder: Option<AngraHinder>,
}

impl Forslaget {
    /// Förslaget väntar, och allt i det går att genomföra (krav G14).
    pub fn godkannbart(&self) -> bool {
        self.status == Status::Vantar && self.hinder.is_empty()
    }

    /// Förslaget är godkänt, och går att ångra (krav G15).
    pub fn angrabart(&self) -> bool {
        self.status == Status::Godkant && self.angra_hinder.is_none()
    }

    /// Innehållet är raderat (krav G17).
    pub fn raderat(&self) -> bool {
        self.motivering.is_none()
    }

    /// Förslaget lägger till ett betalkonto eller byter det förvalda, och ändrar alltså vart
    /// pengar kan betalas (krav W103).
    pub fn andrar_betalning(&self) -> bool {
        self.andringar.iter().any(|andring| {
            matches!(
                andring,
                Forslagsandring::BetalkontoTillagt { .. }
                    | Forslagsandring::ForvaltBetalkonto { .. }
            )
        })
    }
}

/// Företagets förslag om leverantörer (krav W102 och W104).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForslagVy {
    pub organisation: Organisation,
    /// Förslagen som väntar, det äldsta först.
    pub vantar: Vec<Forslaget>,
    /// De tio senast beslutade, det senaste beslutet först.
    pub beslutade: Vec<Forslaget>,
    /// Leverantörerna som ett förslag som väntar vill ändra (krav W87 och W92).
    pub leverantorer: BTreeSet<i64>,
}

/// Varför något inte gick. Texten har inga uppgifter ur förslaget, så att den går att logga (krav
/// H8).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Företaget finns inte, eller så är användaren inte kopplad till det (krav V21).
    #[error("företaget finns inte eller är inte användarens")]
    NotFound,
    /// Företaget har redan 20 förslag om leverantörer som väntar (krav G16).
    #[error("företaget har redan 20 förslag om leverantörer som väntar")]
    TooMany,
    /// Förslaget går inte att spara (krav G13).
    #[error("förslaget går inte att spara")]
    Invalid(Box<Ogiltigt>),
    /// Förslaget finns inte i företaget.
    #[error("förslaget finns inte")]
    Gone,
    /// Förslaget har inte den status som beslutet kräver (krav S38).
    #[error("förslaget har redan beslutats")]
    Changed,
    /// Något i förslaget går inte längre, och inget har ändrats (krav G14).
    #[error("förslaget går inte att godkänna")]
    Blocked(Vec<Hinder>),
    /// Krav G15.
    #[error("förslaget går inte att ångra")]
    NotUndoable(AngraHinder),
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

impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        match error {
            super::Error::NotFound => Self::NotFound,
            super::Error::File(error) => Self::File(error),
            super::Error::Corrupt(error) => Self::Corrupt(error),
            other => Self::Corrupt(other.to_string()),
        }
    }
}

/// Förslagen om leverantörer i användarens företag.
#[derive(Clone, Debug)]
pub struct Forslag {
    leverantorer: Leverantorer,
}

impl Forslag {
    pub fn new(db: &Database, clock: Clock) -> Self {
        Self {
            leverantorer: Leverantorer::new(db, clock),
        }
    }

    /// Sparar förslaget om det går att genomföra (krav G11–G13 och G16). Registret ändras inte.
    /// `user` är användaren i tillgången.
    pub async fn create(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag: &NyttForslag,
        avsandare: &Avsandare,
    ) -> Result<Sparat, Error> {
        let forslag_id = self
            .leverantorer
            .write_from(user, id, None, async |conn, utfor| {
                let vantar: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM leverantorforslag WHERE status = 'vantar'",
                )
                .fetch_one(&mut *conn)
                .await?;
                if vantar >= VANTAR_MAX as i64 {
                    return Err(Error::TooMany);
                }
                let andringar = validate(conn, forslag).await?;
                insert(conn, forslag, &andringar, avsandare, utfor).await
            })
            .await?;
        log(
            user,
            id,
            forslag_id,
            avsandare.grant_id,
            forslag.nummer,
            "forslag_skapat",
        );
        Ok(Sparat {
            id: forslag_id,
            status: Status::Vantar,
        })
    }

    /// Förslagen som väntar och de tio senast beslutade (krav W102 och W104).
    pub async fn read(&self, user: UserId, id: &OrganisationId) -> Result<ForslagVy, Error> {
        let (organisation, mut conn) = self.leverantorer.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin().await?;
            let vantar: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM leverantorforslag WHERE status = 'vantar' ORDER BY id",
            )
            .fetch_all(&mut *tx)
            .await?;
            // Ångrandet räknas som ett beslut.
            let beslutade: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM leverantorforslag WHERE status <> 'vantar'
                 ORDER BY coalesce(angrat_at, beslut_at) DESC, id DESC LIMIT ?",
            )
            .bind(BESLUTADE_ANTAL as i64)
            .fetch_all(&mut *tx)
            .await?;
            let mut lists = (Vec::new(), Vec::new());
            for id in vantar {
                lists.0.push(load(&mut tx, id).await?);
            }
            for id in beslutade {
                lists.1.push(load(&mut tx, id).await?);
            }
            tx.commit().await?;
            Ok::<_, Error>(lists)
        }
        .await;
        close(conn).await;
        let (vantar, beslutade) = result?;
        let leverantorer = vantar
            .iter()
            .filter_map(|forslag: &Forslaget| forslag.nummer)
            .collect();
        Ok(ForslagVy {
            organisation,
            vantar,
            beslutade,
            leverantorer,
        })
    }

    /// Genomför allt i förslaget i en händelse, eller inget (krav G14).
    pub async fn approve(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag_id: i64,
    ) -> Result<Forslaget, Error> {
        let (forslaget, typ, nummer) = self
            .leverantorer
            .write_from(user, id, Some(forslag_id), async |conn, utfor| {
                let forslaget = load(conn, forslag_id).await?;
                if forslaget.status != Status::Vantar {
                    return Err(Error::Changed);
                }
                if !forslaget.hinder.is_empty() {
                    return Err(Error::Blocked(forslaget.hinder));
                }
                let handelse = match forslaget.nummer {
                    None => register(conn, &forslaget.andringar, utfor).await?,
                    Some(nummer) => change(conn, nummer, &forslaget.andringar, utfor).await?,
                };
                // Numret och statusen sätts i samma UPDATE, som schemat kräver.
                sqlx::query(
                    "UPDATE leverantorforslag
                     SET status = 'godkant', nummer = ?, beslut_at = ?, beslut_user_id = ?,
                         beslut_user_name = ?
                     WHERE id = ?",
                )
                .bind(handelse.1)
                .bind(utfor.at)
                .bind(utfor.user.0)
                .bind(utfor.user_name)
                .bind(forslag_id)
                .execute(&mut *conn)
                .await?;
                Ok((load(conn, forslag_id).await?, handelse.0, handelse.1))
            })
            .await?;
        super::log(user, id, typ, nummer);
        log_beslut(user, id, &forslaget, "forslag_godkant");
        Ok(forslaget)
    }

    /// Avvisar förslaget utan att ändra registret (krav G15). Innehållet i en registrering
    /// raderas (krav G17).
    pub async fn reject(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag_id: i64,
    ) -> Result<Forslaget, Error> {
        let forslaget = self
            .leverantorer
            .write_from(user, id, Some(forslag_id), async |conn, utfor| {
                let forslaget = load(conn, forslag_id).await?;
                if forslaget.status != Status::Vantar {
                    return Err(Error::Changed);
                }
                sqlx::query(
                    "UPDATE leverantorforslag
                     SET status = 'avvisat', beslut_at = ?, beslut_user_id = ?,
                         beslut_user_name = ?
                     WHERE id = ?",
                )
                .bind(utfor.at)
                .bind(utfor.user.0)
                .bind(utfor.user_name)
                .bind(forslag_id)
                .execute(&mut *conn)
                .await?;
                if forslaget.typ == Typ::Registrera {
                    for statement in [
                        "DELETE FROM leverantorforslag_falt WHERE forslag_id = ?",
                        "UPDATE leverantorforslag SET motivering = NULL WHERE id = ?",
                    ] {
                        sqlx::query(statement)
                            .bind(forslag_id)
                            .execute(&mut *conn)
                            .await?;
                    }
                }
                load(conn, forslag_id).await
            })
            .await?;
        log_beslut(user, id, &forslaget, "forslag_avvisat");
        Ok(forslaget)
    }

    /// Sätter tillbaka värdena före ett godkänt förslag, eller tar bort leverantören som det
    /// registrerade (krav G15).
    pub async fn undo(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag_id: i64,
    ) -> Result<Forslaget, Error> {
        let (forslaget, typ, nummer) = self
            .leverantorer
            .write_from(user, id, Some(forslag_id), async |conn, utfor| {
                let forslaget = load(conn, forslag_id).await?;
                if forslaget.status != Status::Godkant {
                    return Err(Error::Changed);
                }
                if let Some(hinder) = forslaget.angra_hinder {
                    return Err(Error::NotUndoable(hinder));
                }
                let nummer = forslaget.nummer.ok_or_else(|| corrupt(forslag_id))?;
                let typ = match forslaget.typ {
                    // Raderar också innehållet i förslaget (krav G17).
                    Typ::Registrera => {
                        super::delete(conn, nummer, utfor).await?;
                        HandelseTyp::Borttagen
                    }
                    Typ::Andra => {
                        restore(conn, nummer, utfor).await?;
                        HandelseTyp::Andrad
                    }
                };
                sqlx::query(
                    "UPDATE leverantorforslag
                     SET status = 'angrat', angrat_at = ?, angrat_user_id = ?,
                         angrat_user_name = ?
                     WHERE id = ?",
                )
                .bind(utfor.at)
                .bind(utfor.user.0)
                .bind(utfor.user_name)
                .bind(forslag_id)
                .execute(&mut *conn)
                .await?;
                Ok((load(conn, forslag_id).await?, typ, nummer))
            })
            .await?;
        super::log(user, id, typ, nummer);
        log_beslut(user, id, &forslaget, "forslag_angrat");
        Ok(forslaget)
    }
}

/// Loggar förslaget med dess id, tillgångens id, typen och leverantörsnumret när det finns, aldrig
/// innehållet (krav H8 och G16).
fn log(
    user: UserId,
    id: &OrganisationId,
    forslag_id: i64,
    grant_id: i64,
    nummer: Option<i64>,
    typ: &str,
) {
    info!(
        user_id = user.0,
        organisation_id = %id,
        forslag_id,
        grant_id,
        typ,
        nummer,
        "förslaget om en leverantör är sparat eller beslutat"
    );
}

fn log_beslut(user: UserId, id: &OrganisationId, forslaget: &Forslaget, typ: &str) {
    log(
        user,
        id,
        forslaget.id,
        forslaget.grant_id,
        forslaget.nummer,
        typ,
    );
}

fn corrupt(forslag_id: i64) -> Error {
    Error::Corrupt(format!("ett ogiltigt förslag {forslag_id}"))
}

/// Om ett förslag om leverantören väntar (krav V17 och G15).
pub(super) async fn vantar(conn: &mut SqliteConnection, nummer: i64) -> Result<bool, super::Error> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM leverantorforslag WHERE nummer = ? AND status = 'vantar')",
    )
    .bind(nummer)
    .fetch_one(conn)
    .await?)
}

/// Prövar förslaget mot registret som det är, och svarar med raderna som ska sparas (krav G13).
async fn validate(
    conn: &mut SqliteConnection,
    forslag: &NyttForslag,
) -> Result<Vec<Forslagsandring>, Error> {
    let mut ogiltigt = Ogiltigt::default();
    let motivering = forslag.motivering.trim();
    if motivering.is_empty() {
        ogiltigt.motivering = Some(MotiveringFel::Missing);
    } else if motivering.chars().count() > MOTIVERING_MAX {
        ogiltigt.motivering = Some(MotiveringFel::TooLong);
    }
    let leverantor = match forslag.nummer {
        None => None,
        Some(nummer) => {
            let Some(leverantor) = find(conn, nummer).await? else {
                ogiltigt.leverantor_saknas = true;
                return Err(Error::Invalid(Box::new(ogiltigt)));
            };
            Some(leverantor)
        }
    };

    // Uppgifterna som inte är med i förslaget prövas också, eftersom ett nytt land kan göra ett
    // nummer som står kvar ogiltigt (krav V18).
    let nu = leverantor
        .as_ref()
        .map(Leverantor::varden)
        .unwrap_or_default();
    let mut uppgifter = nu.clone();
    uppgifter.extend(forslag.uppgifter.clone());
    let (varden, mut errors) = super::parse(&som_text(uppgifter));
    check_unique(conn, forslag.nummer, &varden, &mut errors).await?;
    if matches!(
        errors.organisationsnummer,
        Some(OrganisationsnummerProblem::Exists { .. })
    ) && personnummer(&varden, Uppgift::Organisationsnummer)
    {
        errors.organisationsnummer = None;
    }
    ogiltigt.uppgifter = errors;
    let konton = leverantor.map(|l| l.betalkonton).unwrap_or_default();
    let (kontoandringar, kontofel) =
        validate_konton(&konton, &forslag.betalkonton, forslag.nummer.is_some());
    ogiltigt.betalkonton = kontofel;
    if ogiltigt != Ogiltigt::default() {
        return Err(Error::Invalid(Box::new(ogiltigt)));
    }

    let mut andringar: Vec<Forslagsandring> = diff(&nu, &varden)
        .into_iter()
        .filter_map(|andring| match andring {
            Andring::Uppgift {
                uppgift,
                fore,
                efter,
            } => Some(Forslagsandring::Uppgift {
                uppgift,
                fore,
                efter,
                i_dag: None,
            }),
            _ => None,
        })
        .chain(kontoandringar)
        .collect();
    if andringar.is_empty() {
        // Att inget ändras får inte bekräfta ett personnummer (krav M35).
        andringar.extend(
            forslag
                .uppgifter
                .keys()
                .filter(|uppgift| personnummer(&varden, **uppgift))
                .map(|&uppgift| Forslagsandring::Uppgift {
                    uppgift,
                    fore: varde(&nu, uppgift),
                    efter: varde(&varden, uppgift),
                    i_dag: None,
                }),
        );
    }
    if andringar.is_empty() {
        ogiltigt.andrar_inget = true;
        return Err(Error::Invalid(Box::new(ogiltigt)));
    }
    Ok(andringar)
}

fn personnummer(varden: &Varden, uppgift: Uppgift) -> bool {
    let land = varden.get(&Uppgift::Land).map_or("", String::as_str);
    varden
        .get(&uppgift)
        .is_some_and(|sparat| har_personnummer(uppgift, land, sparat))
}

/// Värdena som texten i formuläret, så att de prövas av samma regler som där.
fn som_text(mut varden: Varden) -> Uppgifter {
    let mut ta = |uppgift| varden.remove(&uppgift).unwrap_or_default();
    Uppgifter {
        namn: ta(Uppgift::Namn),
        land: ta(Uppgift::Land),
        organisationsnummer: ta(Uppgift::Organisationsnummer),
        momsregistreringsnummer: ta(Uppgift::Momsregistreringsnummer),
        adress: ta(Uppgift::Adress),
        postnummer: ta(Uppgift::Postnummer),
        ort: ta(Uppgift::Ort),
        epost: ta(Uppgift::Epost),
        betalningsvillkor: ta(Uppgift::Betalningsvillkor),
    }
}

/// Prövar ändringarna av betalkonton mot leverantörens `konton` (krav V22–V24).
///
/// Raderna står i den ordning de genomförs: de nya betalkontona med det förvalda först, bytet av
/// det förvalda och sist de som tas bort. Så har leverantören hela tiden ett förvalt betalkonto,
/// och det som tas bort är inte förvalt längre.
fn validate_konton(
    konton: &[Betalkonto],
    andringar: &[NyKontoandring],
    finns: bool,
) -> (Vec<Forslagsandring>, Vec<(usize, KontoFel)>) {
    let mut fel = Vec::new();
    let mut nya: Vec<(NyttBetalkonto, bool)> = Vec::new();
    let mut borttagna: Vec<(usize, &Betalkonto)> = Vec::new();
    let mut gor_forvalt: Vec<(usize, i64)> = Vec::new();
    // Hur många betalkonton som ska bli förvalda, också de som har andra fel.
    let mut forvalda = 0;
    for (plats, andring) in (1..).zip(andringar) {
        if let NyKontoandring::LaggTill { forvalt: true, .. } | NyKontoandring::GorForvalt(_) =
            andring
        {
            forvalda += 1;
            if forvalda == 2 {
                fel.push((plats, KontoFel::FleraForvalda));
            }
        }
        match andring {
            NyKontoandring::LaggTill { konto, forvalt } => match betalkonto::parse(konto) {
                Err(errors) => fel.push((plats, KontoFel::Falt(errors))),
                Ok(nytt) => {
                    // Ett personnummer som leverantören redan har ger inget fel (krav M35).
                    let finns_redan = konton.iter().any(|konto| nytt.is(konto))
                        && !nytt.is_personnummer()
                        || nya.iter().any(|(annat, _)| nytt.is_same(annat));
                    if finns_redan {
                        fel.push((
                            plats,
                            KontoFel::Falt(BetalkontoErrors {
                                nummer: Some(NummerError::Exists),
                                ..BetalkontoErrors::default()
                            }),
                        ));
                    } else {
                        nya.push((nytt, *forvalt));
                    }
                }
            },
            NyKontoandring::TaBort(_) | NyKontoandring::GorForvalt(_) if !finns => {
                fel.push((plats, KontoFel::KraverNummer));
            }
            NyKontoandring::TaBort(id) => match konton.iter().find(|konto| konto.id == *id) {
                Some(konto) if borttagna.iter().all(|(_, borttaget)| borttaget.id != *id) => {
                    borttagna.push((plats, konto));
                }
                _ => fel.push((plats, KontoFel::FinnsInte)),
            },
            NyKontoandring::GorForvalt(id) => {
                if konton.iter().any(|konto| konto.id == *id) {
                    gor_forvalt.push((plats, *id));
                } else {
                    fel.push((plats, KontoFel::FinnsInte));
                }
            }
        }
    }

    let forra = konton.iter().find(|konto| konto.forvalt);
    let nytt_forvalt = nya
        .iter()
        .find(|(_, forvalt)| *forvalt)
        .map(|(nytt, _)| (nytt.clone(), None))
        .or_else(|| {
            let (_, id) = gor_forvalt.first()?;
            let konto = konton.iter().find(|konto| konto.id == *id)?;
            Some((konto.uppgifter(), Some(konto.id)))
        });
    // Betalkontot som är förvalt efter förslaget, när det finns redan nu.
    let blir_forvalt = match &nytt_forvalt {
        Some((_, id)) => *id,
        None => forra.map(|konto| konto.id),
    };
    let kvar = nya.len() + konton.len() - borttagna.len();
    if let Some((plats, _)) = borttagna
        .iter()
        .find(|(_, konto)| Some(konto.id) == blir_forvalt)
        && kvar > 0
        // Har det nya förvalda betalkontot ett eget fel går det inte att säga än.
        && (forvalda == 0 || nytt_forvalt.is_some())
    {
        fel.push((*plats, KontoFel::Forvalt));
    }
    if !fel.is_empty() {
        fel.sort_by_key(|(plats, _)| *plats);
        return (Vec::new(), fel);
    }

    // Det första betalkontot blir förvalt av sig självt (krav V23).
    if konton.is_empty()
        && nytt_forvalt.is_none()
        && let Some((_, forvalt)) = nya.first_mut()
    {
        *forvalt = true;
    }
    nya.sort_by_key(|(_, forvalt)| !forvalt);
    borttagna.sort_by_key(|(_, konto)| Some(konto.id) == blir_forvalt);
    let mut rader: Vec<Forslagsandring> = nya
        .into_iter()
        .map(|(konto, forvalt)| Forslagsandring::BetalkontoTillagt { konto, forvalt })
        .collect();
    if let Some((forra, (efter, efter_id))) = forra.zip(nytt_forvalt)
        && Some(forra.id) != efter_id
    {
        rader.push(Forslagsandring::ForvaltBetalkonto {
            fore: forra.clone(),
            efter,
            efter_id,
        });
    }
    rader.extend(
        borttagna
            .into_iter()
            .map(|(_, konto)| Forslagsandring::BetalkontoBorttaget(konto.clone())),
    );
    (rader, fel)
}

/// Sparar förslaget med dess rader och svarar med id:t (krav G11 och G12).
async fn insert(
    conn: &mut SqliteConnection,
    forslag: &NyttForslag,
    andringar: &[Forslagsandring],
    avsandare: &Avsandare,
    utfor: &Utfor<'_>,
) -> Result<i64, Error> {
    let typ = if forslag.nummer.is_some() {
        Typ::Andra
    } else {
        Typ::Registrera
    };
    let forslag_id = sqlx::query(
        "INSERT INTO leverantorforslag (typ, nummer, motivering, status, at, user_id, user_name,
                                        grant_id, client_id, client_name)
         VALUES (?, ?, ?, 'vantar', ?, ?, ?, ?, ?, ?)",
    )
    .bind(typ.as_str())
    .bind(forslag.nummer)
    .bind(forslag.motivering.trim())
    .bind(utfor.at)
    .bind(utfor.user.0)
    .bind(utfor.user_name)
    .bind(avsandare.grant_id)
    .bind(&avsandare.client_id)
    .bind(&avsandare.client_name)
    .execute(&mut *conn)
    .await?
    .last_insert_rowid();
    for (ordning, andring) in (1_i64..).zip(andringar) {
        let sparat = |varde: &Option<Varde>| varde.as_ref().map(|varde| varde.sparat.clone());
        let befintligt = |konto: &Betalkonto| (Some(konto.id), konto.uppgifter());
        let (falt, varden, konton, forvalt) = match andring {
            Forslagsandring::Uppgift {
                uppgift,
                fore,
                efter,
                ..
            } => (
                uppgift.as_str(),
                [sparat(fore), sparat(efter)],
                [None, None],
                None,
            ),
            Forslagsandring::BetalkontoTillagt { konto, forvalt } => (
                "betalkonto_tillagt",
                [None, Some(konto.nummer.clone())],
                [None, Some((None, konto.clone()))],
                Some(*forvalt),
            ),
            Forslagsandring::BetalkontoBorttaget(konto) => (
                "betalkonto_borttaget",
                [Some(konto.nummer.clone()), None],
                [Some(befintligt(konto)), None],
                Some(konto.forvalt),
            ),
            Forslagsandring::ForvaltBetalkonto {
                fore,
                efter,
                efter_id,
            } => (
                "betalkonto_forvalt",
                [Some(fore.nummer.clone()), Some(efter.nummer.clone())],
                [Some(befintligt(fore)), Some((*efter_id, efter.clone()))],
                None,
            ),
        };
        let mut query = sqlx::query(
            "INSERT INTO leverantorforslag_falt
                 (forslag_id, ordning, falt, forvalt,
                  fore, fore_id, fore_sort, fore_clearingnummer, fore_bic,
                  efter, efter_id, efter_sort, efter_clearingnummer, efter_bic)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(forslag_id)
        .bind(ordning)
        .bind(falt)
        .bind(forvalt);
        for (varde, konto) in varden.into_iter().zip(konton) {
            let (id, konto) = konto.unzip();
            query = query
                .bind(varde)
                .bind(id.flatten())
                .bind(konto.as_ref().map(|konto| konto.sort.as_str()))
                .bind(
                    konto
                        .as_ref()
                        .and_then(|konto| konto.clearingnummer.clone()),
                )
                .bind(konto.and_then(|konto| konto.bic));
        }
        query.execute(&mut *conn).await?;
    }
    Ok(forslag_id)
}

/// Värdena som uppgifterna i förslaget ger, utifrån `varden`.
fn med_forslaget(mut varden: Varden, andringar: &[Forslagsandring]) -> Varden {
    for andring in andringar {
        if let Forslagsandring::Uppgift { uppgift, efter, .. } = andring {
            satt(&mut varden, *uppgift, efter.as_ref());
        }
    }
    varden
}

fn satt(varden: &mut Varden, uppgift: Uppgift, varde: Option<&Varde>) {
    match varde {
        Some(varde) => varden.insert(uppgift, varde.sparat.clone()),
        None => varden.remove(&uppgift),
    };
}

/// Registrerar leverantören i förslaget och svarar med händelsens typ och leverantörsnumret.
async fn register(
    conn: &mut SqliteConnection,
    andringar: &[Forslagsandring],
    utfor: &Utfor<'_>,
) -> Result<(HandelseTyp, i64), Error> {
    let varden = med_forslaget(Varden::new(), andringar);
    let betalkonton: Vec<NyttBetalkonto> = andringar
        .iter()
        .filter_map(|andring| match andring {
            Forslagsandring::BetalkontoTillagt { konto, .. } => Some(konto.clone()),
            _ => None,
        })
        .collect();
    let registrerad = super::insert(conn, &varden, &betalkonton, utfor).await?;
    Ok((registrerad.handelse.typ, registrerad.leverantor.nummer))
}

/// Ändrar leverantören enligt förslaget, med allt i en händelse, och svarar som [`register`].
async fn change(
    conn: &mut SqliteConnection,
    nummer: i64,
    andringar: &[Forslagsandring],
    utfor: &Utfor<'_>,
) -> Result<(HandelseTyp, i64), Error> {
    let leverantor = find(conn, nummer).await?.ok_or_else(|| {
        Error::Corrupt(format!(
            "ett förslag om leverantör {nummer}, som inte finns"
        ))
    })?;
    let varden = med_forslaget(leverantor.varden(), andringar);
    let mut gjorda = super::update(conn, &leverantor, &varden).await?;
    for andring in andringar {
        let konton = lasta_konton(conn, nummer).await?;
        match andring {
            Forslagsandring::Uppgift { .. } => {}
            Forslagsandring::BetalkontoTillagt { konto, forvalt } => gjorda
                .extend(betalkonto::insert(conn, nummer, &konton, None, konto, *forvalt).await?),
            // Ett nytt betalkonto blev förvalt när det lades till.
            Forslagsandring::ForvaltBetalkonto { efter_id: None, .. } => {}
            Forslagsandring::ForvaltBetalkonto {
                efter_id: Some(id), ..
            } => {
                let konto = med_id(&konton, *id)?;
                gjorda.extend(betalkonto::make_forvalt(conn, &konton, konto).await?);
            }
            Forslagsandring::BetalkontoBorttaget(borttaget) => {
                let konto = med_id(&konton, borttaget.id)?;
                gjorda.push(betalkonto::delete(conn, konto).await?);
            }
        }
    }
    match finish(conn, leverantor, gjorda, utfor).await? {
        Andrat::Changed { handelse, .. } => Ok((handelse.typ, nummer)),
        Andrat::Unchanged(_) => Err(Error::Corrupt(
            "ett förslag som inte ändrar något".to_owned(),
        )),
    }
}

/// Gör det omvända mot leverantörens senaste händelse, som är den som godkännandet skrev, i
/// omvänd ordning (krav G15). Ett borttaget betalkonto får tillbaka sitt id.
async fn restore(conn: &mut SqliteConnection, nummer: i64, utfor: &Utfor<'_>) -> Result<(), Error> {
    let leverantor = find(conn, nummer).await?;
    let godkannandet = historik(conn, nummer).await?.into_iter().next();
    let (leverantor, godkannandet) = leverantor
        .zip(godkannandet)
        .ok_or_else(|| Error::Corrupt(format!("ingen leverantör {nummer} att ångra")))?;
    let mut gjorda = super::update(
        conn,
        &leverantor,
        &fore(&leverantor, &godkannandet.andringar),
    )
    .await?;
    for andring in godkannandet.andringar.iter().rev() {
        let konton = lasta_konton(conn, nummer).await?;
        match andring {
            Andring::Uppgift { .. } => {}
            Andring::BetalkontoTillagt(konto) => {
                let konto = med_id(&konton, konto.id)?;
                gjorda.push(betalkonto::delete(conn, konto).await?);
            }
            Andring::BetalkontoBorttaget(konto) => gjorda.extend(
                betalkonto::insert(
                    conn,
                    nummer,
                    &konton,
                    Some(konto.id),
                    &konto.uppgifter(),
                    konto.forvalt,
                )
                .await?,
            ),
            Andring::ForvaltBetalkonto { fore, .. } => {
                let konto = med_id(&konton, fore.id)?;
                gjorda.extend(betalkonto::make_forvalt(conn, &konton, konto).await?);
            }
        }
    }
    finish(conn, leverantor, gjorda, utfor).await?;
    Ok(())
}

/// Leverantörens värden som de var före ändringarna.
fn fore(leverantor: &Leverantor, andringar: &[Andring]) -> Varden {
    let mut varden = leverantor.varden();
    for andring in andringar {
        if let Andring::Uppgift { uppgift, fore, .. } = andring {
            satt(&mut varden, *uppgift, fore.as_ref());
        }
    }
    varden
}

/// Betalkontot med id:t. Det finns, eftersom förslaget har prövats.
fn med_id(konton: &[Betalkonto], id: i64) -> Result<&Betalkonto, Error> {
    konton
        .iter()
        .find(|konto| konto.id == id)
        .ok_or_else(|| Error::Corrupt(format!("inget betalkonto {id}")))
}

/// Varför förslaget inte går att godkänna med registret som det är (krav G14). `leverantor` är
/// `None` för en registrering.
async fn hinder(
    conn: &mut SqliteConnection,
    leverantor: Option<&Leverantor>,
    andringar: &[Forslagsandring],
) -> Result<Vec<Hinder>, Error> {
    let mut hinder = Vec::new();
    let mut add = |nytt: Hinder| {
        if !hinder.contains(&nytt) {
            hinder.push(nytt);
        }
    };
    let nu = leverantor.map(Leverantor::varden).unwrap_or_default();
    let mut foreslagna = BTreeSet::new();
    for andring in andringar {
        let Forslagsandring::Uppgift {
            uppgift,
            fore,
            efter,
            ..
        } = andring
        else {
            continue;
        };
        foreslagna.insert(*uppgift);
        let sparat = |varde: &Option<Varde>| varde.as_ref().map(|varde| varde.sparat.clone());
        let nu = nu.get(uppgift).cloned();
        if nu != sparat(fore) {
            add(Hinder::UppgiftAndrad(*uppgift));
        } else if let Some(leverantor) = leverantor
            && nu == sparat(efter)
        {
            // Bara ett personnummer sparas i ett förslag som inte ändrar det (krav M35).
            add(Hinder::HarRedan {
                uppgift: *uppgift,
                nummer: leverantor.nummer,
                namn: leverantor.namn.clone(),
            });
        }
    }
    let varden = med_forslaget(nu, andringar);
    let (_, errors) = super::parse(&som_text(varden.clone()));
    for uppgift in Uppgift::ALLA {
        if errors.has(uppgift) {
            // Allt gick att spara när förslaget skapades. Ett föreslaget nummer som inte går nu
            // beror på att landet är bytt, och ett annat på att det är ifyllt sedan dess.
            add(Hinder::UppgiftAndrad(if foreslagna.contains(&uppgift) {
                Uppgift::Land
            } else {
                uppgift
            }));
        }
    }
    if let Some((nummer, namn)) = upptaget(conn, leverantor.map(|l| l.nummer), &varden).await? {
        add(Hinder::HarRedan {
            uppgift: Uppgift::Organisationsnummer,
            nummer,
            namn,
        });
    }

    let konton = leverantor.map_or(&[][..], |leverantor| &leverantor.betalkonton);
    let finns = |id: i64| konton.iter().any(|konto| konto.id == id);
    let forvalt_nu = konton.iter().find(|konto| konto.forvalt);
    // Det förvalda byts från `forvalt_da`, som är `None` när leverantören inte hade något.
    let (mut byter, mut forvalt_da) = (false, None);
    let mut borttagna = BTreeSet::new();
    let mut tillagda = 0;
    for andring in andringar {
        match andring {
            Forslagsandring::Uppgift { .. } => {}
            Forslagsandring::BetalkontoTillagt { konto, forvalt } => {
                tillagda += 1;
                byter |= forvalt;
                if konton.iter().any(|befintligt| konto.is(befintligt)) {
                    add(Hinder::KontoFinns(konto.clone()));
                }
            }
            Forslagsandring::ForvaltBetalkonto {
                fore,
                efter,
                efter_id,
            } => {
                byter = true;
                forvalt_da = Some(fore.id);
                if efter_id.is_some_and(|id| !finns(id)) {
                    add(Hinder::KontoBorta(efter.clone()));
                }
            }
            Forslagsandring::BetalkontoBorttaget(konto) => {
                borttagna.insert(konto.id);
                if !finns(konto.id) {
                    add(Hinder::KontoBorta(konto.uppgifter()));
                }
            }
        }
    }
    if byter {
        if forvalt_nu.map(|konto| konto.id) != forvalt_da {
            add(Hinder::ForvaltAndrat);
        }
    } else if let Some(konto) = forvalt_nu
        && borttagna.contains(&konto.id)
        && (tillagda > 0 || konton.iter().any(|konto| !borttagna.contains(&konto.id)))
    {
        add(Hinder::KontoForvalt(konto.uppgifter()));
    }
    Ok(hinder)
}

/// En annan leverantör än `egen` som har samma land och organisationsnummer (krav V8).
async fn upptaget(
    conn: &mut SqliteConnection,
    egen: Option<i64>,
    varden: &Varden,
) -> Result<Option<(i64, String)>, Error> {
    let mut errors = FieldErrors::default();
    check_unique(conn, egen, varden, &mut errors).await?;
    Ok(match errors.organisationsnummer {
        Some(OrganisationsnummerProblem::Exists { nummer, namn, .. }) => Some((nummer, namn)),
        _ => None,
    })
}

/// Varför ett godkänt förslag inte går att ångra (krav G15). `leverantor` är den som förslaget
/// gäller, om den finns.
async fn angra_hinder(
    conn: &mut SqliteConnection,
    forslag_id: i64,
    typ: Typ,
    leverantor: Option<&Leverantor>,
) -> Result<Option<AngraHinder>, Error> {
    let Some(leverantor) = leverantor else {
        return Ok(Some(AngraHinder::Borttagen));
    };
    let nummer = leverantor.nummer;
    // Varje ändring efter godkännandet skriver en senare händelse.
    let senaste = historik(conn, nummer).await?.into_iter().next();
    let Some(godkannandet) = senaste.filter(|handelse| {
        handelse
            .forslag
            .as_ref()
            .is_some_and(|forslag| forslag.id == forslag_id)
    }) else {
        return Ok(Some(AngraHinder::Andrad));
    };
    if vantar(conn, nummer).await? {
        return Ok(Some(AngraHinder::AnnatForslag));
    }
    if typ == Typ::Andra {
        let varden = fore(leverantor, &godkannandet.andringar);
        if let Some((nummer, namn)) = upptaget(conn, Some(nummer), &varden).await? {
            return Ok(Some(AngraHinder::Organisationsnummer { nummer, namn }));
        }
    }
    Ok(None)
}

#[derive(sqlx::FromRow)]
struct Row {
    typ: String,
    nummer: Option<i64>,
    motivering: Option<String>,
    status: String,
    at: String,
    user_id: i64,
    user_name: String,
    grant_id: i64,
    client_id: String,
    client_name: Option<String>,
    beslut_at: Option<String>,
    beslut_user_id: Option<i64>,
    beslut_user_name: Option<String>,
    angrat_at: Option<String>,
    angrat_user_id: Option<i64>,
    angrat_user_name: Option<String>,
}

/// Förslaget med det som webben behöver, eller `Gone` när det inte finns.
async fn load(conn: &mut SqliteConnection, forslag_id: i64) -> Result<Forslaget, Error> {
    let row: Row = sqlx::query_as(
        "SELECT typ, nummer, motivering, status, at, user_id, user_name, grant_id, client_id,
                client_name, beslut_at, beslut_user_id, beslut_user_name, angrat_at,
                angrat_user_id, angrat_user_name
         FROM leverantorforslag WHERE id = ?",
    )
    .bind(forslag_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::Gone)?;
    let typ = [Typ::Registrera, Typ::Andra]
        .into_iter()
        .find(|typ| typ.as_str() == row.typ)
        .ok_or_else(|| corrupt(forslag_id))?;
    let status = [
        Status::Vantar,
        Status::Godkant,
        Status::Avvisat,
        Status::Angrat,
    ]
    .into_iter()
    .find(|status| status.as_str() == row.status)
    .ok_or_else(|| corrupt(forslag_id))?;
    let leverantor = match row.nummer {
        Some(nummer) => find(conn, nummer).await?,
        None => None,
    };
    let i_dag = leverantor
        .as_ref()
        .filter(|_| status == Status::Vantar)
        .map(Leverantor::varden);
    let land = leverantor.as_ref().map(|leverantor| &*leverantor.land);
    let andringar = andringar(conn, forslag_id, land, i_dag.as_ref()).await?;
    let hinder = if status == Status::Vantar {
        hinder(conn, leverantor.as_ref(), &andringar).await?
    } else {
        Vec::new()
    };
    let angra_hinder = if status == Status::Godkant {
        angra_hinder(conn, forslag_id, typ, leverantor.as_ref()).await?
    } else {
        None
    };
    let tid = |at: &str| parse_time(at).map_err(super::Error::from);
    let beslut = |at: Option<String>, user_id: Option<i64>, user_name: Option<String>| {
        Ok::<_, Error>(match (at, user_id, user_name) {
            (Some(at), Some(user_id), Some(user_name)) => Some(Beslut {
                at: tid(&at)?,
                user_id: UserId(user_id),
                user_name,
            }),
            _ => None,
        })
    };
    Ok(Forslaget {
        id: forslag_id,
        typ,
        nummer: row.nummer,
        namn: leverantor.map(|leverantor| leverantor.namn),
        motivering: row.motivering,
        status,
        at: tid(&row.at)?,
        user_id: UserId(row.user_id),
        user_name: row.user_name,
        grant_id: row.grant_id,
        client_id: row.client_id,
        program: row.client_name,
        andringar,
        hinder,
        beslut: beslut(row.beslut_at, row.beslut_user_id, row.beslut_user_name)?,
        angrat: beslut(row.angrat_at, row.angrat_user_id, row.angrat_user_name)?,
        angra_hinder,
    })
}

#[derive(sqlx::FromRow)]
struct FaltRow {
    falt: String,
    forvalt: Option<bool>,
    fore: Option<String>,
    fore_id: Option<i64>,
    fore_sort: Option<String>,
    fore_clearingnummer: Option<String>,
    fore_bic: Option<String>,
    efter: Option<String>,
    efter_id: Option<i64>,
    efter_sort: Option<String>,
    efter_clearingnummer: Option<String>,
    efter_bic: Option<String>,
}

/// Raderna i förslaget, i ordning. Organisationsnumret visas med landet i förslaget, eller med
/// leverantörens `land` när förslaget inte byter det.
async fn andringar(
    conn: &mut SqliteConnection,
    forslag_id: i64,
    land: Option<&str>,
    i_dag: Option<&Varden>,
) -> Result<Vec<Forslagsandring>, Error> {
    let rows: Vec<FaltRow> = sqlx::query_as(
        "SELECT falt, forvalt, fore, fore_id, fore_sort, fore_clearingnummer, fore_bic,
                efter, efter_id, efter_sort, efter_clearingnummer, efter_bic
         FROM leverantorforslag_falt WHERE forslag_id = ? ORDER BY ordning",
    )
    .bind(forslag_id)
    .fetch_all(conn)
    .await?;
    let start: Varden = land
        .map(|land| (Uppgift::Land, land.to_owned()))
        .into_iter()
        .collect();
    let (mut fore, mut efter) = (start.clone(), start);
    for row in &rows {
        if let Some(uppgift) = Uppgift::parse(&row.falt) {
            for (varden, text) in [(&mut fore, &row.fore), (&mut efter, &row.efter)] {
                match text {
                    Some(text) => varden.insert(uppgift, text.clone()),
                    None => varden.remove(&uppgift),
                };
            }
        }
    }
    rows.into_iter()
        .map(|row| {
            if let Some(uppgift) = Uppgift::parse(&row.falt) {
                return Ok(Forslagsandring::Uppgift {
                    uppgift,
                    fore: varde(&fore, uppgift),
                    efter: varde(&efter, uppgift),
                    i_dag: i_dag.and_then(|varden| varde(varden, uppgift)),
                });
            }
            row.betalkonto().ok_or_else(|| corrupt(forslag_id))
        })
        .collect()
}

impl FaltRow {
    fn betalkonto(self) -> Option<Forslagsandring> {
        let konto = |sort: Option<String>, nummer: Option<String>, clearingnummer, bic| {
            Some(NyttBetalkonto {
                sort: Sort::parse(&sort?)?,
                nummer: nummer?,
                clearingnummer,
                bic,
            })
        };
        let fore = konto(
            self.fore_sort,
            self.fore,
            self.fore_clearingnummer,
            self.fore_bic,
        );
        let efter = konto(
            self.efter_sort,
            self.efter,
            self.efter_clearingnummer,
            self.efter_bic,
        );
        let befintligt = |konto: NyttBetalkonto, id: Option<i64>, forvalt: bool| {
            Some(Betalkonto {
                id: id?,
                sort: konto.sort,
                nummer: konto.nummer,
                clearingnummer: konto.clearingnummer,
                bic: konto.bic,
                forvalt,
            })
        };
        Some(match self.falt.as_str() {
            "betalkonto_tillagt" => Forslagsandring::BetalkontoTillagt {
                konto: efter?,
                forvalt: self.forvalt?,
            },
            "betalkonto_borttaget" => Forslagsandring::BetalkontoBorttaget(befintligt(
                fore?,
                self.fore_id,
                self.forvalt?,
            )?),
            "betalkonto_forvalt" => Forslagsandring::ForvaltBetalkonto {
                fore: befintligt(fore?, self.fore_id, true)?,
                efter: efter?,
                efter_id: self.efter_id,
            },
            _ => return None,
        })
    }
}
