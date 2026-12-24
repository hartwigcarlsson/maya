//! Förslag från AI-klienter och användarens beslut om dem (spec 006, krav G1–G10).
//!
//! Tabellerna `forslag` och `forslag_andring` ligger i företagets fil och skapas av
//! `org_migrations/0003_kontoplan.sql`.
//!
//! Ett förslag prövas mot kontoplanen när det skapas (krav G3) och på nytt när det godkänns
//! (krav G6). Godkänn och ångra gör ändringarna med samma funktioner i [`crate::kontoplan`] som
//! webben, med förslagets id i händelserna. Varje publik funktion slår upp företaget genom
//! användarens koppling (krav J8), och varje ändring görs i en transaktion med
//! `BEGIN IMMEDIATE` (krav J9).

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use sqlx::{Connection, SqliteConnection};
use tracing::info;

use crate::{
    Database,
    auth::{Clock, UserId},
    kontoplan::{self, Konto, Kontogrupp, NamnError, Utfor, kontogrupp_for, parse_namn},
    organisation::{LinkedFileError, Organisation, OrganisationId, Organisations},
};

/// Det längsta en motivering får vara, i tecken (krav M21).
pub const MOTIVERING_MAX: usize = 2000;

/// Det största antalet ändringar i ett förslag (krav G1).
pub const ANDRINGAR_MAX: usize = 100;

/// Det största antalet förslag som väntar i ett företag (krav G4).
pub const VANTAR_MAX: usize = 20;

/// Antalet beslutade förslag som visas (krav W78).
pub const BESLUTADE_ANTAL: usize = 10;

/// Vad en ändring gör (krav G2). Namnen är de i `forslag_andring.typ` och i MCP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AndringTyp {
    LaggTill,
    BytNamn,
    Inaktivera,
    Aktivera,
    TaBort,
}

impl AndringTyp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LaggTill => "lagg_till",
            Self::BytNamn => "byt_namn",
            Self::Inaktivera => "inaktivera",
            Self::Aktivera => "aktivera",
            Self::TaBort => "ta_bort",
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        Some(match input {
            "lagg_till" => Self::LaggTill,
            "byt_namn" => Self::BytNamn,
            "inaktivera" => Self::Inaktivera,
            "aktivera" => Self::Aktivera,
            "ta_bort" => Self::TaBort,
            _ => return None,
        })
    }

    /// Lägg till och byt namn har ett namn.
    pub fn has_namn(self) -> bool {
        matches!(self, Self::LaggTill | Self::BytNamn)
    }
}

/// En ändring som programmet föreslår. Numret är ett heltal som det kommer i anropet, och
/// prövas här (krav M23).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NyAndring {
    pub typ: AndringTyp,
    pub nummer: i64,
    /// Bara för lägg till och byt namn. För de andra typerna används det inte.
    pub namn: Option<String>,
}

/// Ett förslag som programmet vill spara (krav G1 och M21).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NyttForslag {
    pub motivering: String,
    pub andringar: Vec<NyAndring>,
}

/// Tillgången och programmet som förslaget kommer från, som de är när förslaget skapas
/// (krav M25).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Avsandare {
    /// `oauth_grant.id`.
    pub grant_id: i64,
    pub client_id: String,
    /// `oauth_client.name`, `None` för ett program utan namn.
    pub client_name: Option<String>,
}

/// Varför en ändring inte går att göra med kontoplanen som den är (krav G3, G6 och W77).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hinder {
    /// Lägg till ett nummer som finns, med kontots namn och läge.
    FinnsRedan { namn: String, aktiv: bool },
    /// Byt namn, inaktivera, aktivera eller ta bort ett konto som inte finns.
    FinnsInte,
    /// Aktivera ett aktivt konto.
    RedanAktivt,
    /// Inaktivera ett inaktivt konto.
    RedanInaktivt,
    /// Byt namn till det namn som kontot redan har.
    HeterRedan { namn: String },
}

impl Hinder {
    /// Orsaken i kortet för förslaget (krav W77), till exempel "konto 1940 är redan inaktivt".
    pub fn orsak(&self, nummer: u16) -> String {
        match self {
            Self::FinnsRedan { namn, .. } => format!("konto {nummer} finns redan ({namn})"),
            Self::FinnsInte => format!("konto {nummer} finns inte längre"),
            Self::RedanAktivt => format!("konto {nummer} är redan aktivt"),
            Self::RedanInaktivt => format!("konto {nummer} är redan inaktivt"),
            Self::HeterRedan { namn } => format!("konto {nummer} heter redan {namn}"),
        }
    }
}

/// Varför en ändring i ett nytt förslag inte går (krav M23). En ändring får ett fel, det första
/// i ordningen nummer, flera ändringar med numret, namnet och kontoplanen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AndringFel {
    /// Inte ett nummer mellan 1000 och 8999 (krav J2).
    Nummer,
    /// Numret står i flera ändringar (krav G2). Gäller varje ändring med numret.
    FleraAndringar,
    /// Namnet saknas, är för långt eller har styrtecken (krav J3).
    Namn(NamnError),
    Hinder(Hinder),
}

/// Varför hela förslaget inte går (krav M23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForslagFel {
    MotiveringSaknas,
    /// Över 2 000 tecken.
    MotiveringForLang,
    /// Listan med ändringar är tom.
    IngaAndringar,
    /// Över 100 ändringar.
    ForMangaAndringar,
}

/// Felen i ett förslag som inte sparas (krav G3 och M23).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ogiltigt {
    pub forslag: Vec<ForslagFel>,
    /// Ändringens plats från 1 och felet, i ordning.
    pub andringar: Vec<(usize, AndringFel)>,
}

/// En ändring som inte går att genomföra när förslaget godkänns (krav G6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blockerad {
    pub ordning: u8,
    pub nummer: u16,
    pub hinder: Hinder,
}

/// Förslagets status (krav G1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Vantar,
    Godkant,
    Avvisat,
    Angrat,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vantar => "vantar",
            Self::Godkant => "godkant",
            Self::Avvisat => "avvisat",
            Self::Angrat => "angrat",
        }
    }
}

/// En ändring i ett sparat förslag, med det som vyerna behöver (krav W77 och W78).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Andring {
    /// Platsen i förslaget, från 1.
    pub ordning: u8,
    pub typ: AndringTyp,
    pub nummer: u16,
    /// Namnet i förslaget, för lägg till och byt namn.
    pub namn: Option<String>,
    /// Kontogruppen som numret hör till, för lägg till ("Kontogrupp 69 Övriga externa
    /// kostnader").
    pub kontogrupp: Option<Kontogrupp>,
    /// Kontots namn i dag, för byt namn när kontot finns ("Heter i dag <namn>").
    pub namn_i_dag: Option<String>,
    /// Varför ändringen inte går att göra nu. Bara för förslag som väntar.
    pub hinder: Option<Hinder>,
}

/// Vem som beslutade eller ångrade, och när (krav G1 och G5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beslut {
    /// I hela sekunder, UTC.
    pub at: Timestamp,
    pub user_id: UserId,
    /// Användarens namn vid tillfället.
    pub user_name: String,
}

/// Ett sparat förslag (krav G1, W77 och W78).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forslaget {
    pub id: i64,
    pub motivering: String,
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
    /// Ändringarna i ordning.
    pub andringar: Vec<Andring>,
    /// Godkännandet eller avvisandet.
    pub beslut: Option<Beslut>,
    pub angrat: Option<Beslut>,
    /// Ett godkänt förslag vars konton inte har ändrats efter godkännandet (krav G8 och W79).
    pub angrabart: bool,
}

impl Forslaget {
    /// Ändringarna som inte går att göra nu (krav W77).
    pub fn hinder(&self) -> impl Iterator<Item = &Andring> {
        self.andringar
            .iter()
            .filter(|andring| andring.hinder.is_some())
    }

    /// Förslaget väntar och varje ändring går att göra (krav G6 och W77).
    pub fn godkannbart(&self) -> bool {
        self.status == Status::Vantar && self.hinder().next().is_none()
    }
}

/// Företagets förslag (krav W77 och W78).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForslagVy {
    pub organisation: Organisation,
    /// Förslagen som väntar, det äldsta först.
    pub vantar: Vec<Forslaget>,
    /// De tio senast beslutade, det senaste beslutet först.
    pub beslutade: Vec<Forslaget>,
    /// Kontona som ett förslag som väntar vill ändra eller lägga till (krav W74 och W76).
    pub konton: BTreeSet<u16>,
}

/// Varför något inte gick.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Företaget finns inte, eller så är användaren inte kopplad till det (krav J8).
    #[error("företaget finns inte eller är inte användarens")]
    NotFound,
    #[error("företaget har ingen kontoplan")]
    NoKontoplan,
    /// Företaget har redan 20 förslag som väntar (krav G4).
    #[error("företaget har redan 20 förslag som väntar")]
    TooMany,
    /// Förslaget går inte att spara (krav G3 och M23).
    #[error("förslaget går inte att spara: {0:?}")]
    Invalid(Ogiltigt),
    /// Förslaget finns inte i företaget.
    #[error("förslaget finns inte")]
    Gone,
    /// Förslaget har inte den status som beslutet kräver, till exempel godkänn på ett avvisat
    /// förslag (krav S32).
    #[error("förslaget har redan beslutats")]
    Changed,
    /// En ändring går inte längre att göra, och inget har ändrats (krav G6).
    #[error("förslaget går inte att godkänna: {0:?}")]
    Blocked(Vec<Blockerad>),
    /// Ett av kontona har ändrats efter godkännandet (krav G8).
    #[error("förslaget går inte att ångra")]
    NotUndoable,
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

impl From<kontoplan::Error> for Error {
    fn from(error: kontoplan::Error) -> Self {
        match error {
            kontoplan::Error::NotFound => Self::NotFound,
            kontoplan::Error::NoKontoplan => Self::NoKontoplan,
            kontoplan::Error::File(error) => Self::File(error),
            kontoplan::Error::Corrupt(error) => Self::Corrupt(error),
            other => Self::Corrupt(other.to_string()),
        }
    }
}

/// Förslagen i användarens företag.
#[derive(Clone, Debug)]
pub struct Forslag {
    db: Database,
    organisations: Organisations,
    clock: Clock,
}

impl Forslag {
    pub fn new(db: &Database, clock: Clock) -> Self {
        Self {
            db: db.clone(),
            organisations: Organisations::new(db),
            clock,
        }
    }

    /// Sparar förslaget om varje ändring går att göra (krav G1–G4, M22, M23 och M25). `user` är
    /// användaren i tillgången.
    pub async fn create(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag: &NyttForslag,
        avsandare: &Avsandare,
    ) -> Result<Forslaget, Error> {
        let user_name = kontoplan::user_name(&self.db, user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            if !kontoplan::has_kontoplan(&mut tx).await? {
                return Err(Error::NoKontoplan);
            }
            let vantar: i64 =
                sqlx::query_scalar("SELECT count(*) FROM forslag WHERE status = 'vantar'")
                    .fetch_one(&mut *tx)
                    .await?;
            if vantar >= VANTAR_MAX as i64 {
                return Err(Error::TooMany);
            }
            let kontext = Kontext::read(&mut tx).await?;
            let (motivering, andringar) =
                validate(forslag, &kontext.konton).map_err(Error::Invalid)?;
            let at = kontoplan::db_time(self.clock.now_seconds());
            let forslag_id = sqlx::query(
                "INSERT INTO forslag (motivering, status, at, user_id, user_name, grant_id,
                                      client_id, client_name)
                 VALUES (?, 'vantar', ?, ?, ?, ?, ?, ?)",
            )
            .bind(&motivering)
            .bind(&at)
            .bind(user.0)
            .bind(&user_name)
            .bind(avsandare.grant_id)
            .bind(&avsandare.client_id)
            .bind(&avsandare.client_name)
            .execute(&mut *tx)
            .await?
            .last_insert_rowid();
            for (ordning, andring) in (1i64..).zip(&andringar) {
                sqlx::query(
                    "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer, namn)
                     VALUES (?, ?, ?, ?, ?)",
                )
                .bind(forslag_id)
                .bind(ordning)
                .bind(andring.typ.as_str())
                .bind(andring.nummer)
                .bind(&andring.namn)
                .execute(&mut *tx)
                .await?;
            }
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id: Some(forslag_id),
            };
            kontoplan::insert_forslag_event(&mut tx, "forslag_skapat", &utfor).await?;
            let forslaget = kontext.load(&mut tx, forslag_id).await?;
            tx.commit().await?;
            Ok(forslaget)
        }
        .await;
        kontoplan::close(conn).await;
        let forslaget = result?;
        log(
            user,
            id,
            &forslaget,
            "forslag_skapat",
            "förslaget är sparat",
        );
        Ok(forslaget)
    }

    /// Förslagen som väntar och de tio senast beslutade (krav W77 och W78). Utan kontoplan finns
    /// inga förslag.
    pub async fn read(&self, user: UserId, id: &OrganisationId) -> Result<ForslagVy, Error> {
        let (organisation, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin().await?;
            if !kontoplan::has_kontoplan(&mut tx).await? {
                return Ok::<_, Error>((Vec::new(), Vec::new()));
            }
            let kontext = Kontext::read(&mut tx).await?;
            let vantar: Vec<i64> =
                sqlx::query_scalar("SELECT id FROM forslag WHERE status = 'vantar' ORDER BY id")
                    .fetch_all(&mut *tx)
                    .await?;
            // Det senaste beslutet först: ångrandet räknas som ett beslut, och händelsernas
            // ordning skiljer beslut med samma tid.
            let beslutade: Vec<i64> = sqlx::query_scalar(
                "SELECT f.id FROM forslag AS f
                 WHERE f.status <> 'vantar'
                 ORDER BY coalesce(f.angrat_at, f.beslut_at) DESC,
                          (SELECT max(h.id) FROM kontohandelse AS h WHERE h.forslag_id = f.id)
                              DESC
                 LIMIT ?",
            )
            .bind(BESLUTADE_ANTAL as i64)
            .fetch_all(&mut *tx)
            .await?;
            let mut lists = (Vec::new(), Vec::new());
            for id in vantar {
                lists.0.push(kontext.load(&mut tx, id).await?);
            }
            for id in beslutade {
                lists.1.push(kontext.load(&mut tx, id).await?);
            }
            tx.commit().await?;
            Ok(lists)
        }
        .await;
        kontoplan::close(conn).await;
        let (vantar, beslutade) = result?;
        let konton = vantar
            .iter()
            .flat_map(|forslag: &Forslaget| forslag.andringar.iter().map(|a| a.nummer))
            .collect();
        Ok(ForslagVy {
            organisation,
            vantar,
            beslutade,
            konton,
        })
    }

    /// Genomför alla ändringar i ordning, eller ingen (krav G6).
    pub async fn approve(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag_id: i64,
    ) -> Result<Forslaget, Error> {
        let user_name = kontoplan::user_name(&self.db, user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            let (kontext, forslaget) = Kontext::forslag(&mut tx, forslag_id).await?;
            if forslaget.status != Status::Vantar {
                return Err(Error::Changed);
            }
            let blockerade: Vec<Blockerad> = forslaget
                .andringar
                .iter()
                .filter_map(|andring| {
                    Some(Blockerad {
                        ordning: andring.ordning,
                        nummer: andring.nummer,
                        hinder: andring.hinder.clone()?,
                    })
                })
                .collect();
            if !blockerade.is_empty() {
                return Err(Error::Blocked(blockerade));
            }
            let at = kontoplan::db_time(self.clock.now_seconds());
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id: Some(forslag_id),
            };
            let mut gjorda = Vec::new();
            for andring in &forslaget.andringar {
                let nummer = andring.nummer;
                let typ = match andring.typ {
                    AndringTyp::LaggTill => {
                        let namn = andring.namn.as_deref().ok_or_else(|| corrupt(andring))?;
                        kontoplan::insert_konto(&mut tx, nummer, namn, true, false, &utfor).await?;
                        "tillagt"
                    }
                    AndringTyp::BytNamn => {
                        let namn = andring.namn.clone().ok_or_else(|| corrupt(andring))?;
                        let mut konto = find(&mut tx, andring).await?;
                        kontoplan::rename(&mut tx, &mut konto, namn, &utfor).await?;
                        "namn_andrat"
                    }
                    AndringTyp::Inaktivera | AndringTyp::Aktivera => {
                        let aktiv = andring.typ == AndringTyp::Aktivera;
                        let mut konto = find(&mut tx, andring).await?;
                        kontoplan::set_aktiv(&mut tx, &mut konto, aktiv, &utfor).await?;
                        kontoplan::aktiv_typ(aktiv)
                    }
                    AndringTyp::TaBort => {
                        let konto = find(&mut tx, andring).await?;
                        kontoplan::delete(&mut tx, &konto, &utfor).await?;
                        "borttaget"
                    }
                };
                gjorda.push((typ, nummer));
            }
            sqlx::query(
                "UPDATE forslag
                 SET status = 'godkant', beslut_at = ?, beslut_user_id = ?, beslut_user_name = ?
                 WHERE id = ?",
            )
            .bind(&at)
            .bind(user.0)
            .bind(&user_name)
            .bind(forslag_id)
            .execute(&mut *tx)
            .await?;
            kontoplan::insert_forslag_event(&mut tx, "forslag_godkant", &utfor).await?;
            let forslaget = kontext.load(&mut tx, forslag_id).await?;
            tx.commit().await?;
            Ok((forslaget, gjorda))
        }
        .await;
        kontoplan::close(conn).await;
        let (forslaget, gjorda) = result?;
        for (typ, nummer) in gjorda {
            kontoplan::log_forslag(user, id, typ, nummer, forslag_id);
        }
        log(
            user,
            id,
            &forslaget,
            "forslag_godkant",
            "förslaget är godkänt",
        );
        Ok(forslaget)
    }

    /// Avvisar förslaget utan att ändra kontoplanen (krav G7).
    pub async fn reject(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag_id: i64,
    ) -> Result<Forslaget, Error> {
        let user_name = kontoplan::user_name(&self.db, user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            let (kontext, forslaget) = Kontext::forslag(&mut tx, forslag_id).await?;
            if forslaget.status != Status::Vantar {
                return Err(Error::Changed);
            }
            let at = kontoplan::db_time(self.clock.now_seconds());
            sqlx::query(
                "UPDATE forslag
                 SET status = 'avvisat', beslut_at = ?, beslut_user_id = ?, beslut_user_name = ?
                 WHERE id = ?",
            )
            .bind(&at)
            .bind(user.0)
            .bind(&user_name)
            .bind(forslag_id)
            .execute(&mut *tx)
            .await?;
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id: Some(forslag_id),
            };
            kontoplan::insert_forslag_event(&mut tx, "forslag_avvisat", &utfor).await?;
            let forslaget = kontext.load(&mut tx, forslag_id).await?;
            tx.commit().await?;
            Ok(forslaget)
        }
        .await;
        kontoplan::close(conn).await;
        let forslaget = result?;
        log(
            user,
            id,
            &forslaget,
            "forslag_avvisat",
            "förslaget är avvisat",
        );
        Ok(forslaget)
    }

    /// Gör det omvända mot godkännandet, i omvänd ordning, om inget av kontona har ändrats
    /// sedan (krav G8). Ändringarna pekar på förslaget.
    pub async fn undo(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag_id: i64,
    ) -> Result<Forslaget, Error> {
        let user_name = kontoplan::user_name(&self.db, user).await?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
            let (kontext, forslaget) = Kontext::forslag(&mut tx, forslag_id).await?;
            if forslaget.status != Status::Godkant {
                return Err(Error::Changed);
            }
            if !forslaget.angrabart {
                return Err(Error::NotUndoable);
            }
            let at = kontoplan::db_time(self.clock.now_seconds());
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id: Some(forslag_id),
            };
            let mut gjorda = Vec::new();
            for andring in forslaget.andringar.iter().rev() {
                let nummer = andring.nummer;
                let typ = match andring.typ {
                    AndringTyp::LaggTill => {
                        let konto = find(&mut tx, andring).await?;
                        kontoplan::delete(&mut tx, &konto, &utfor).await?;
                        "borttaget"
                    }
                    AndringTyp::BytNamn => {
                        let namn = godkand_handelse(&mut tx, forslag_id, andring).await?.namn;
                        let mut konto = find(&mut tx, andring).await?;
                        kontoplan::rename(&mut tx, &mut konto, namn, &utfor).await?;
                        "namn_andrat"
                    }
                    AndringTyp::Inaktivera | AndringTyp::Aktivera => {
                        let aktiv = andring.typ == AndringTyp::Inaktivera;
                        let mut konto = find(&mut tx, andring).await?;
                        kontoplan::set_aktiv(&mut tx, &mut konto, aktiv, &utfor).await?;
                        kontoplan::aktiv_typ(aktiv)
                    }
                    AndringTyp::TaBort => {
                        let borttaget = godkand_handelse(&mut tx, forslag_id, andring).await?;
                        kontoplan::insert_konto(
                            &mut tx,
                            nummer,
                            &borttaget.namn,
                            borttaget.aktiv,
                            borttaget.fran_urvalet,
                            &utfor,
                        )
                        .await?;
                        "tillagt"
                    }
                };
                gjorda.push((typ, nummer));
            }
            sqlx::query(
                "UPDATE forslag
                 SET status = 'angrat', angrat_at = ?, angrat_user_id = ?, angrat_user_name = ?
                 WHERE id = ?",
            )
            .bind(&at)
            .bind(user.0)
            .bind(&user_name)
            .bind(forslag_id)
            .execute(&mut *tx)
            .await?;
            kontoplan::insert_forslag_event(&mut tx, "forslag_angrat", &utfor).await?;
            let forslaget = kontext.load(&mut tx, forslag_id).await?;
            tx.commit().await?;
            Ok((forslaget, gjorda))
        }
        .await;
        kontoplan::close(conn).await;
        let (forslaget, gjorda) = result?;
        for (typ, nummer) in gjorda {
            kontoplan::log_forslag(user, id, typ, nummer, forslag_id);
        }
        log(
            user,
            id,
            &forslaget,
            "forslag_angrat",
            "förslaget är ångrat",
        );
        Ok(forslaget)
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
}

/// Loggar förslaget med förslagets id och tillgångens id, aldrig motiveringen eller namnen
/// (krav H6 och G10).
fn log(user: UserId, id: &OrganisationId, forslag: &Forslaget, typ: &str, message: &str) {
    info!(
        user_id = user.0,
        organisation_id = %id,
        forslag_id = forslag.id,
        grant_id = forslag.grant_id,
        typ,
        "{message}"
    );
}

/// En ändring som har gått igenom prövningen.
struct Giltig {
    typ: AndringTyp,
    nummer: u16,
    namn: Option<String>,
}

/// Prövar motiveringen och varje ändring mot kontoplanen som den är (krav G2, G3 och M23).
/// Svarar med motiveringen utan blanksteg runt om och ändringarna med prövade nummer och namn.
fn validate(
    forslag: &NyttForslag,
    konton: &BTreeMap<u16, Konto>,
) -> Result<(String, Vec<Giltig>), Ogiltigt> {
    let mut ogiltigt = Ogiltigt::default();
    let motivering = forslag.motivering.trim();
    if motivering.is_empty() {
        ogiltigt.forslag.push(ForslagFel::MotiveringSaknas);
    } else if motivering.chars().count() > MOTIVERING_MAX {
        ogiltigt.forslag.push(ForslagFel::MotiveringForLang);
    }
    if forslag.andringar.is_empty() {
        ogiltigt.forslag.push(ForslagFel::IngaAndringar);
    }
    // Över 100 ändringar prövas inte en och en.
    if forslag.andringar.len() > ANDRINGAR_MAX {
        ogiltigt.forslag.push(ForslagFel::ForMangaAndringar);
        return Err(ogiltigt);
    }
    let mut antal: BTreeMap<i64, usize> = BTreeMap::new();
    for andring in &forslag.andringar {
        *antal.entry(andring.nummer).or_default() += 1;
    }
    let mut giltiga = Vec::new();
    for (plats, andring) in (1..).zip(&forslag.andringar) {
        let nummer = match u16::try_from(andring.nummer) {
            Ok(nummer @ 1000..=8999) => nummer,
            _ => {
                ogiltigt.andringar.push((plats, AndringFel::Nummer));
                continue;
            }
        };
        if antal[&andring.nummer] > 1 {
            ogiltigt.andringar.push((plats, AndringFel::FleraAndringar));
            continue;
        }
        let namn = if andring.typ.has_namn() {
            match parse_namn(andring.namn.as_deref().unwrap_or_default()) {
                Ok(namn) => Some(namn),
                Err(error) => {
                    ogiltigt.andringar.push((plats, AndringFel::Namn(error)));
                    continue;
                }
            }
        } else {
            None
        };
        if let Some(hinder) = hinder(andring.typ, namn.as_deref(), konton.get(&nummer)) {
            ogiltigt.andringar.push((plats, AndringFel::Hinder(hinder)));
            continue;
        }
        giltiga.push(Giltig {
            typ: andring.typ,
            nummer,
            namn,
        });
    }
    if ogiltigt.forslag.is_empty() && ogiltigt.andringar.is_empty() {
        Ok((motivering.to_owned(), giltiga))
    } else {
        Err(ogiltigt)
    }
}

/// Varför ändringen inte går att göra med kontot som det är, eller `None` om den går
/// (krav J4–J7).
fn hinder(typ: AndringTyp, namn: Option<&str>, konto: Option<&Konto>) -> Option<Hinder> {
    let Some(konto) = konto else {
        return (typ != AndringTyp::LaggTill).then_some(Hinder::FinnsInte);
    };
    match typ {
        AndringTyp::LaggTill => Some(Hinder::FinnsRedan {
            namn: konto.namn.clone(),
            aktiv: konto.aktiv,
        }),
        AndringTyp::BytNamn if namn == Some(konto.namn.as_str()) => Some(Hinder::HeterRedan {
            namn: konto.namn.clone(),
        }),
        AndringTyp::Inaktivera if !konto.aktiv => Some(Hinder::RedanInaktivt),
        AndringTyp::Aktivera if konto.aktiv => Some(Hinder::RedanAktivt),
        _ => None,
    }
}

/// Kontona och kontogrupperna i kontoplanen, som ändringarna i ett förslag jämförs med.
struct Kontext {
    konton: BTreeMap<u16, Konto>,
    kontogrupper: Vec<Kontogrupp>,
}

/// Raden i `forslag`.
type ForslagRow = (
    i64,
    String,
    String,
    String,
    i64,
    String,
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
);

impl Kontext {
    async fn read(conn: &mut SqliteConnection) -> Result<Self, Error> {
        Ok(Self {
            konton: kontoplan::konton(&mut *conn)
                .await?
                .into_iter()
                .map(|konto| (konto.nummer, konto))
                .collect(),
            kontogrupper: kontoplan::kontogrupper(conn).await?,
        })
    }

    /// Kontoplanen och förslaget med id:t, eller `Gone` när förslaget inte finns.
    async fn forslag(
        conn: &mut SqliteConnection,
        forslag_id: i64,
    ) -> Result<(Self, Forslaget), Error> {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM forslag WHERE id = ?)")
            .bind(forslag_id)
            .fetch_one(&mut *conn)
            .await?;
        if !exists {
            return Err(Error::Gone);
        }
        let kontext = Self::read(conn).await?;
        let forslaget = kontext.load(conn, forslag_id).await?;
        Ok((kontext, forslaget))
    }

    /// Förslaget med ändringarna. För ett förslag som väntar har varje ändring det som kortet
    /// behöver: namnet i dag och vad som hindrar den (krav W77). För ett godkänt förslag räknas
    /// ut om det går att ångra (krav G8).
    async fn load(&self, conn: &mut SqliteConnection, forslag_id: i64) -> Result<Forslaget, Error> {
        let (
            id,
            motivering,
            status,
            at,
            user_id,
            user_name,
            grant_id,
            client_id,
            program,
            beslut_at,
            beslut_user_id,
            beslut_user_name,
            angrat_at,
            angrat_user_id,
            angrat_user_name,
        ): ForslagRow = sqlx::query_as(
            "SELECT id, motivering, status, at, user_id, user_name, grant_id, client_id,
                    client_name, beslut_at, beslut_user_id, beslut_user_name, angrat_at,
                    angrat_user_id, angrat_user_name
             FROM forslag WHERE id = ?",
        )
        .bind(forslag_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(Error::Gone)?;
        let status = match status.as_str() {
            "vantar" => Status::Vantar,
            "godkant" => Status::Godkant,
            "avvisat" => Status::Avvisat,
            "angrat" => Status::Angrat,
            _ => return Err(Error::Corrupt(format!("en okänd status {status:?}"))),
        };
        let rows: Vec<(i64, String, i64, Option<String>)> = sqlx::query_as(
            "SELECT ordning, typ, nummer, namn FROM forslag_andring
             WHERE forslag_id = ? ORDER BY ordning",
        )
        .bind(forslag_id)
        .fetch_all(&mut *conn)
        .await?;
        let mut andringar = Vec::with_capacity(rows.len());
        for (ordning, typ, nummer, namn) in rows {
            let corrupt = || Error::Corrupt(format!("en ogiltig ändring i förslag {forslag_id}"));
            let typ = AndringTyp::parse(&typ).ok_or_else(corrupt)?;
            let nummer = u16::try_from(nummer).map_err(|_| corrupt())?;
            let konto = self.konton.get(&nummer);
            let vantar = status == Status::Vantar;
            andringar.push(Andring {
                ordning: u8::try_from(ordning).map_err(|_| corrupt())?,
                typ,
                nummer,
                kontogrupp: (typ == AndringTyp::LaggTill)
                    .then(|| kontogrupp_for(&self.kontogrupper, nummer).cloned())
                    .flatten(),
                namn_i_dag: (vantar && typ == AndringTyp::BytNamn)
                    .then(|| konto.map(|konto| konto.namn.clone()))
                    .flatten(),
                hinder: vantar
                    .then(|| hinder(typ, namn.as_deref(), konto))
                    .flatten(),
                namn,
            });
        }
        let angrabart =
            status == Status::Godkant && angrabart(conn, forslag_id, &andringar).await?;
        let beslut = |at: Option<String>, user_id: Option<i64>, user_name: Option<String>| {
            Ok::<_, Error>(match (at, user_id, user_name) {
                (Some(at), Some(user_id), Some(user_name)) => Some(Beslut {
                    at: kontoplan::parse_time(&at)?,
                    user_id: UserId(user_id),
                    user_name,
                }),
                _ => None,
            })
        };
        Ok(Forslaget {
            id,
            motivering,
            status,
            at: kontoplan::parse_time(&at)?,
            user_id: UserId(user_id),
            user_name,
            grant_id,
            client_id,
            program,
            andringar,
            beslut: beslut(beslut_at, beslut_user_id, beslut_user_name)?,
            angrat: beslut(angrat_at, angrat_user_id, angrat_user_name)?,
            angrabart,
        })
    }
}

/// Ett godkänt förslag går att ångra när den senaste händelsen för vart och ett av kontona är
/// den som godkännandet skrev (krav G8). Ett namnbyte i webben, en borttagning, ett konto som
/// läggs till igen eller ett annat godkänt förslag skriver en senare händelse.
async fn angrabart(
    conn: &mut SqliteConnection,
    forslag_id: i64,
    andringar: &[Andring],
) -> Result<bool, Error> {
    for andring in andringar {
        let senaste: Option<Option<i64>> = sqlx::query_scalar(
            "SELECT forslag_id FROM kontohandelse WHERE nummer = ? ORDER BY id DESC LIMIT 1",
        )
        .bind(andring.nummer)
        .fetch_optional(&mut *conn)
        .await?;
        if senaste != Some(Some(forslag_id)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Kontot som ändringen gäller. Det finns, eftersom ändringen har prövats.
async fn find(conn: &mut SqliteConnection, andring: &Andring) -> Result<Konto, Error> {
    kontoplan::find(conn, andring.nummer)
        .await?
        .ok_or_else(|| corrupt(andring))
}

fn corrupt(andring: &Andring) -> Error {
    Error::Corrupt(format!(
        "en ändring som inte går att göra, {} {}",
        andring.typ.as_str(),
        andring.nummer
    ))
}

/// Det som godkännandet ändrade: namnet före ett namnbyte, eller namnet, läget och ursprunget
/// för ett konto som togs bort.
struct GodkandHandelse {
    namn: String,
    aktiv: bool,
    fran_urvalet: bool,
}

async fn godkand_handelse(
    conn: &mut SqliteConnection,
    forslag_id: i64,
    andring: &Andring,
) -> Result<GodkandHandelse, Error> {
    let typ = match andring.typ {
        AndringTyp::BytNamn => "namn_andrat",
        _ => "borttaget",
    };
    let row: Option<(String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT namn_fore, aktiv, fran_urvalet FROM kontohandelse
         WHERE forslag_id = ? AND nummer = ? AND typ = ?
         ORDER BY id LIMIT 1",
    )
    .bind(forslag_id)
    .bind(andring.nummer)
    .bind(typ)
    .fetch_optional(conn)
    .await?;
    let (namn, aktiv, fran_urvalet) = row.ok_or_else(|| corrupt(andring))?;
    Ok(GodkandHandelse {
        namn,
        aktiv: aktiv == Some(1),
        fran_urvalet: fran_urvalet == Some(1),
    })
}
