//! Leverantörerna i ett företags fil och händelserna för dem (spec 007).
//!
//! Tabellerna skapas av `org_migrations/0004_leverantor.sql`. Leverantörens rad har det som
//! gäller nu, och varje ändring skriver i samma transaktion en händelse med värdet före och efter,
//! så att registret vid en tidigare tidpunkt går att läsa ur händelserna (krav H7).
//!
//! Varje publik funktion tar emot den inloggade användarens id och företagets id och slår upp
//! företaget genom kopplingen, så att ett företag som användaren inte är kopplad till ger samma
//! svar som ett som inte finns. Varje anrop öppnar företagets fil och stänger den efteråt, och
//! varje ändring görs i en transaktion med `BEGIN IMMEDIATE` (krav V21).
//!
//! Loggen har användarens id, företagets id, typen och leverantörsnumret, aldrig uppgifterna
//! (krav H8). Texten i [`Error`] innehåller dem därför inte heller.

pub mod betalkonto;
mod feltext;
pub mod forslag;
pub mod land;
pub mod nummer;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use jiff::Timestamp;
use sqlx::{Connection, SqliteConnection};
use tracing::info;

use crate::{
    Database,
    auth::{Clock, Email, UserId},
    kontoplan::{self, Utfor, close, db_time, parse_time},
    organisation::{LinkedFileError, Organisation, OrganisationId, Organisations, swedish},
};
use nummer::{
    MomsregistreringsnummerError, OrganisationsnummerError, format_organisationsnummer,
    is_personnummer, parse_momsregistreringsnummer, parse_organisationsnummer,
};

pub use crate::kontoplan::{FranForslag, NamnError, parse_namn};
pub use betalkonto::{
    Betalkonto, BetalkontoErrors, BetalkontoHinder, BetalkontoInput, NyttBetalkonto, Sort,
};

/// Den längsta adressen, med radbrytningar (krav V14).
pub const ADRESS_MAX: usize = 200;
pub const POSTNUMMER_MAX: usize = 20;
pub const ORT_MAX: usize = 100;
/// Det längsta betalningsvillkoret i dagar (krav V15).
pub const BETALNINGSVILLKOR_MAX: u16 = 365;

/// En uppgift på en leverantör (krav V2), i den ordning som händelserna har dem.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Uppgift {
    Namn,
    Land,
    Organisationsnummer,
    Momsregistreringsnummer,
    Adress,
    Postnummer,
    Ort,
    Epost,
    Betalningsvillkor,
}

impl Uppgift {
    pub const ALLA: [Self; 9] = [
        Self::Namn,
        Self::Land,
        Self::Organisationsnummer,
        Self::Momsregistreringsnummer,
        Self::Adress,
        Self::Postnummer,
        Self::Ort,
        Self::Epost,
        Self::Betalningsvillkor,
    ];

    /// Kolumnen i `leverantor` och namnet i händelserna.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Namn => "namn",
            Self::Land => "land",
            Self::Organisationsnummer => "organisationsnummer",
            Self::Momsregistreringsnummer => "momsregistreringsnummer",
            Self::Adress => "adress",
            Self::Postnummer => "postnummer",
            Self::Ort => "ort",
            Self::Epost => "epost",
            Self::Betalningsvillkor => "betalningsvillkor",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALLA
            .into_iter()
            .find(|uppgift| uppgift.as_str() == text)
    }
}

/// Uppgifterna så som de sparas. En uppgift som inte är ifylld saknas.
type Varden = BTreeMap<Uppgift, String>;

/// En leverantör med de uppgifter som gäller nu, så som de är sparade (krav V2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leverantor {
    /// Leverantörsnumret (krav V3).
    pub nummer: i64,
    pub namn: String,
    /// Landskoden.
    pub land: String,
    pub organisationsnummer: Option<String>,
    pub momsregistreringsnummer: Option<String>,
    /// Radbrytningar är LF.
    pub adress: Option<String>,
    pub postnummer: Option<String>,
    pub ort: Option<String>,
    pub epost: Option<String>,
    /// Antal dagar.
    pub betalningsvillkor: Option<u16>,
    pub aktiv: bool,
    /// Det förvalda först och sedan i den ordning de lades till (krav W106).
    pub betalkonton: Vec<Betalkonto>,
}

impl Leverantor {
    /// Uppgiften så som den är sparad, eller `None` när den inte är ifylld.
    pub fn sparat(&self, uppgift: Uppgift) -> Option<String> {
        match uppgift {
            Uppgift::Namn => Some(self.namn.clone()),
            Uppgift::Land => Some(self.land.clone()),
            Uppgift::Organisationsnummer => self.organisationsnummer.clone(),
            Uppgift::Momsregistreringsnummer => self.momsregistreringsnummer.clone(),
            Uppgift::Adress => self.adress.clone(),
            Uppgift::Postnummer => self.postnummer.clone(),
            Uppgift::Ort => self.ort.clone(),
            Uppgift::Epost => self.epost.clone(),
            Uppgift::Betalningsvillkor => self.betalningsvillkor.map(|dagar| dagar.to_string()),
        }
    }

    /// Uppgiften så som den visas: landets namn och `556677-8899`.
    pub fn visat(&self, uppgift: Uppgift) -> Option<String> {
        Some(visa(uppgift, &self.land, &self.sparat(uppgift)?))
    }

    /// Om uppgiften är ett personnummer (krav M29).
    pub fn is_personnummer(&self, uppgift: Uppgift) -> bool {
        self.sparat(uppgift)
            .is_some_and(|sparat| har_personnummer(uppgift, &self.land, &sparat))
    }

    fn varden(&self) -> Varden {
        Uppgift::ALLA
            .into_iter()
            .filter_map(|uppgift| Some((uppgift, self.sparat(uppgift)?)))
            .collect()
    }
}

/// Om en sparad uppgift är ett personnummer enligt V6: det svenska organisationsnumret, eller
/// siffrorna i det svenska momsregistreringsnumret (krav M29 och M35).
fn har_personnummer(uppgift: Uppgift, land: &str, sparat: &str) -> bool {
    land == "SE"
        && match uppgift {
            Uppgift::Organisationsnummer => is_personnummer(sparat),
            Uppgift::Momsregistreringsnummer => sparat.get(2..12).is_some_and(is_personnummer),
            _ => false,
        }
}

/// En sparad uppgift så som den visas för en leverantör i `land`.
fn visa(uppgift: Uppgift, land: &str, sparat: &str) -> String {
    match uppgift {
        Uppgift::Land => land::land(sparat)
            .map_or(sparat, |land| land.namn)
            .to_owned(),
        Uppgift::Organisationsnummer => format_organisationsnummer(land, sparat),
        _ => sparat.to_owned(),
    }
}

/// Det som användaren har skrivit i formuläret (krav W89). Tomt är inte ifyllt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uppgifter {
    pub namn: String,
    /// Landskoden.
    pub land: String,
    pub organisationsnummer: String,
    pub momsregistreringsnummer: String,
    pub adress: String,
    pub postnummer: String,
    pub ort: String,
    pub epost: String,
    pub betalningsvillkor: String,
}

/// Landet finns inte i listan (krav V5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LandError;

/// E-postadressen följer inte regeln i spec 002 (krav V14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpostError;

/// Betalningsvillkoret är inte 0–365 dagar (krav V15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BetalningsvillkorError;

/// Varför adressen, postnumret eller orten inte godtas (krav V14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextError {
    TooLong,
    /// Styrtecken, och radbrytningar i postnumret och orten.
    Styrtecken,
}

/// Felet för organisationsnumret (krav V6–V8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrganisationsnummerProblem {
    Invalid(OrganisationsnummerError),
    /// En annan leverantör har samma land och nummer.
    Exists {
        nummer: i64,
        namn: String,
        aktiv: bool,
    },
}

/// Felen i fälten. Alla fält prövas på en gång (krav W91).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldErrors {
    pub namn: Option<NamnError>,
    pub land: Option<LandError>,
    pub organisationsnummer: Option<OrganisationsnummerProblem>,
    pub momsregistreringsnummer: Option<MomsregistreringsnummerError>,
    pub adress: Option<TextError>,
    pub postnummer: Option<TextError>,
    pub ort: Option<TextError>,
    pub epost: Option<EpostError>,
    pub betalningsvillkor: Option<BetalningsvillkorError>,
    pub betalkonto: BetalkontoErrors,
}

impl FieldErrors {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Om uppgiften har ett fel.
    pub fn has(&self, uppgift: Uppgift) -> bool {
        match uppgift {
            Uppgift::Namn => self.namn.is_some(),
            Uppgift::Land => self.land.is_some(),
            Uppgift::Organisationsnummer => self.organisationsnummer.is_some(),
            Uppgift::Momsregistreringsnummer => self.momsregistreringsnummer.is_some(),
            Uppgift::Adress => self.adress.is_some(),
            Uppgift::Postnummer => self.postnummer.is_some(),
            Uppgift::Ort => self.ort.is_some(),
            Uppgift::Epost => self.epost.is_some(),
            Uppgift::Betalningsvillkor => self.betalningsvillkor.is_some(),
        }
    }
}

/// En uppgift i en händelse, så som den sparades och så som den visades med det land som
/// leverantören hade då.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Varde {
    pub sparat: String,
    pub visat: String,
}

/// Det som en händelse ändrade (krav H7 och W94).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Andring {
    Uppgift {
        uppgift: Uppgift,
        fore: Option<Varde>,
        efter: Option<Varde>,
    },
    BetalkontoTillagt(Betalkonto),
    BetalkontoBorttaget(Betalkonto),
    /// Ett annat betalkonto är förvalt. Blev ett nytt betalkonto förvalt i stället för ett annat
    /// har händelsen både `BetalkontoTillagt` och den här.
    ForvaltBetalkonto {
        fore: Betalkonto,
        efter: Betalkonto,
    },
}

/// Vad som hände med en leverantör (krav H7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandelseTyp {
    Registrerad,
    Andrad,
    Inaktiverad,
    Aktiverad,
    Borttagen,
}

impl HandelseTyp {
    const ALLA: [Self; 5] = [
        Self::Registrerad,
        Self::Andrad,
        Self::Inaktiverad,
        Self::Aktiverad,
        Self::Borttagen,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Registrerad => "registrerad",
            Self::Andrad => "andrad",
            Self::Inaktiverad => "inaktiverad",
            Self::Aktiverad => "aktiverad",
            Self::Borttagen => "borttagen",
        }
    }
}

/// Användaren som gjorde en ändring, med namnet vid tillfället.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anvandare {
    pub id: UserId,
    pub namn: String,
}

/// En händelse för en leverantör (krav H7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handelse {
    pub id: i64,
    pub typ: HandelseTyp,
    /// I hela sekunder, UTC.
    pub at: Timestamp,
    pub av: Anvandare,
    pub forslag: Option<FranForslag>,
    /// Tom när leverantören inaktiverades eller aktiverades.
    pub andringar: Vec<Andring>,
}

/// Vad listan visar (krav S37).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Del av namnet, leverantörsnumret eller början av ett annat nummer. Tomt visar alla.
    pub sok: String,
    /// Visa också inaktiva leverantörer.
    pub inaktiva: bool,
}

/// Leverantörerna som filtret visar (krav W87 och W88).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lista {
    pub organisation: Organisation,
    /// Sorterade på namn i svensk ordning.
    pub leverantorer: Vec<Leverantor>,
    /// Alla leverantörer, även inaktiva.
    pub totalt: usize,
    /// De inaktiva bland alla.
    pub inaktiva: usize,
}

/// En leverantör med historiken, den senaste händelsen först (krav W92 och W94). Den första
/// händelsens id är det som formuläret bär med sig (krav V19), och den sista är registreringen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeverantorVy {
    pub organisation: Organisation,
    pub leverantor: Leverantor,
    pub historik: Vec<Handelse>,
}

/// En leverantör är registrerad (krav W90).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registrerad {
    pub leverantor: Leverantor,
    pub handelse: Handelse,
    /// Den första andra leverantören med samma namn, utan hänsyn till skiftläge (krav V20).
    pub samma_namn: Option<i64>,
}

/// Vad en ändring gav.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Andrat {
    /// Allt är som förut, och ingen händelse är skriven.
    Unchanged(Leverantor),
    Changed {
        leverantor: Leverantor,
        handelse: Handelse,
    },
}

/// Hur användarens värde förhåller sig till en uppgift som någon annan har ändrat (krav W93).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Samtidigt {
    /// Användaren har inte ändrat uppgiften.
    BaraAndra,
    /// Användaren har ändrat den till samma värde.
    Samma,
    /// Användaren har skrivit något annat.
    Olika,
}

/// En uppgift som har ändrats sedan sidan öppnades (krav V19 och W93).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndradUppgift {
    pub uppgift: Uppgift,
    /// Den som ändrade uppgiften senast.
    pub av: Anvandare,
    /// Värdet när sidan öppnades.
    pub fore: Option<Varde>,
    /// Värdet som är sparat nu.
    pub efter: Option<Varde>,
    pub samtidigt: Samtidigt,
}

/// Uppgifterna har ändrats sedan sidan öppnades, och inget är sparat (krav V19 och W93).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Konflikt {
    /// Leverantören som den är nu.
    pub leverantor: Leverantor,
    /// Id:t för leverantörens senaste händelse, som formuläret ska bära när det visas igen.
    pub handelse: i64,
    /// Den som ändrade uppgifterna senast. `None` när händelse-id:t inte hör till leverantören.
    pub av: Option<Anvandare>,
    /// Tom när händelse-id:t inte hör till leverantören.
    pub falt: Vec<AndradUppgift>,
}

/// Varför något inte gick.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Företaget finns inte, eller så är användaren inte kopplad till det (krav V21).
    #[error("företaget finns inte eller är inte användarens")]
    NotFound,
    /// Leverantören finns inte, eller inte längre.
    #[error("leverantören finns inte")]
    Gone,
    #[error("fälten går inte att använda")]
    Fields(Box<FieldErrors>),
    #[error("uppgifterna har ändrats sedan sidan öppnades")]
    Konflikt(Box<Konflikt>),
    /// Ett förslag om leverantören väntar, så den går inte att ta bort (krav V17).
    #[error("ett förslag om leverantören väntar")]
    ForslagVantar,
    #[error("betalkontot går inte att ändra: {0:?}")]
    Betalkonto(BetalkontoHinder),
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
            kontoplan::Error::File(error) => Self::File(error),
            other => Self::Corrupt(other.to_string()),
        }
    }
}

/// Leverantörerna i användarens företag.
#[derive(Clone, Debug)]
pub struct Leverantorer {
    db: Database,
    organisations: Organisations,
    clock: Clock,
}

impl Leverantorer {
    pub fn new(db: &Database, clock: Clock) -> Self {
        Self {
            db: db.clone(),
            organisations: Organisations::new(db),
            clock,
        }
    }

    /// Registrerar en leverantör med nästa leverantörsnummer (krav V2–V9, V14, V15 och V20).
    /// Betalkontot är valfritt och blir förvalt (krav V23).
    pub async fn register(
        &self,
        user: UserId,
        id: &OrganisationId,
        uppgifter: &Uppgifter,
        betalkonto: &BetalkontoInput,
    ) -> Result<Registrerad, Error> {
        let registrerad = self
            .write(user, id, async |conn, utfor| {
                let (varden, mut errors) = parse(uppgifter);
                let nytt = if betalkonto.is_empty() {
                    None
                } else {
                    match betalkonto::parse(betalkonto) {
                        Ok(nytt) => Some(nytt),
                        Err(fel) => {
                            errors.betalkonto = fel;
                            None
                        }
                    }
                };
                check_unique(conn, None, &varden, &mut errors).await?;
                if !errors.is_empty() {
                    return Err(Error::Fields(Box::new(errors)));
                }
                insert(conn, &varden, nytt.as_slice(), utfor).await
            })
            .await?;
        log(
            user,
            id,
            registrerad.handelse.typ,
            registrerad.leverantor.nummer,
        );
        Ok(registrerad)
    }

    /// Leverantörerna som filtret visar (krav S37 och W87).
    pub async fn list(
        &self,
        user: UserId,
        id: &OrganisationId,
        filter: &Filter,
    ) -> Result<Lista, Error> {
        self.lista(user, id, filter, true).await
    }

    /// Som [`Self::list`], men sökningen träffar inte ett nummer som är ett personnummer, så att
    /// en AI-klient inte kan pröva fram ett (krav M29). Leverantörerna har kvar numren, och
    /// [`Leverantor::is_personnummer`] och [`Betalkonto::is_personnummer`] säger vilka som inte
    /// får lämnas ut.
    pub async fn list_utan_personnummer(
        &self,
        user: UserId,
        id: &OrganisationId,
        filter: &Filter,
    ) -> Result<Lista, Error> {
        self.lista(user, id, filter, false).await
    }

    /// Sökningen görs här och inte i SQL, eftersom SQLite inte gör om å, ä och ö till gemener.
    async fn lista(
        &self,
        user: UserId,
        id: &OrganisationId,
        filter: &Filter,
        personnummer: bool,
    ) -> Result<Lista, Error> {
        let (organisation, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin().await?;
            let alla = alla(&mut tx).await?;
            tx.commit().await?;
            Ok::<_, Error>(alla)
        }
        .await;
        close(conn).await;
        let mut leverantorer = result?;
        let totalt = leverantorer.len();
        let inaktiva = leverantorer.iter().filter(|l| !l.aktiv).count();
        let sok = Sokning::new(&filter.sok, personnummer);
        leverantorer.retain(|l| (filter.inaktiva || l.aktiv) && sok.matches(l));
        leverantorer.sort_by(|a, b| {
            swedish(&a.namn, &b.namn)
                .then_with(|| a.namn.cmp(&b.namn))
                .then_with(|| a.nummer.cmp(&b.nummer))
        });
        Ok(Lista {
            organisation,
            leverantorer,
            totalt,
            inaktiva,
        })
    }

    /// En leverantör med historiken (krav W92 och W94).
    pub async fn leverantor(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: i64,
    ) -> Result<LeverantorVy, Error> {
        let (organisation, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn.begin().await?;
            let leverantor = find(&mut tx, nummer).await?.ok_or(Error::Gone)?;
            let historik = historik(&mut tx, nummer).await?;
            tx.commit().await?;
            Ok::<_, Error>((leverantor, historik))
        }
        .await;
        close(conn).await;
        let (leverantor, historik) = result?;
        Ok(LeverantorVy {
            organisation,
            leverantor,
            historik,
        })
    }

    /// Ändrar uppgifterna (krav V18). `handelse` är id:t för leverantörens senaste händelse när
    /// sidan öppnades. Har uppgifterna ändrats sedan dess sparas inget, och det prövas före felen
    /// i fälten, så att en gammal flik inte får fel för värden som redan är bytta (krav V19).
    pub async fn change(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: i64,
        handelse: i64,
        uppgifter: &Uppgifter,
    ) -> Result<Andrat, Error> {
        let andrat = self
            .write(user, id, async |conn, utfor| {
                let leverantor = find(conn, nummer).await?.ok_or(Error::Gone)?;
                let historik = historik(conn, nummer).await?;
                if let Some(konflikt) = konflikt(&leverantor, &historik, handelse, uppgifter)? {
                    return Err(Error::Konflikt(Box::new(konflikt)));
                }
                let (varden, mut errors) = parse(uppgifter);
                check_unique(conn, Some(nummer), &varden, &mut errors).await?;
                if !errors.is_empty() {
                    return Err(Error::Fields(Box::new(errors)));
                }
                let andringar = update(conn, &leverantor, &varden).await?;
                finish(conn, leverantor, andringar, utfor).await
            })
            .await?;
        log_andrat(user, id, &andrat);
        Ok(andrat)
    }

    /// Inaktiverar eller aktiverar leverantören. Är läget redan det skrivs ingen händelse (krav
    /// V16).
    pub async fn set_aktiv(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: i64,
        aktiv: bool,
    ) -> Result<Andrat, Error> {
        let andrat = self
            .write(user, id, async |conn, utfor| {
                let leverantor = find(conn, nummer).await?.ok_or(Error::Gone)?;
                if leverantor.aktiv == aktiv {
                    return Ok(Andrat::Unchanged(leverantor));
                }
                sqlx::query("UPDATE leverantor SET aktiv = ? WHERE nummer = ?")
                    .bind(i64::from(aktiv))
                    .bind(nummer)
                    .execute(&mut *conn)
                    .await?;
                let typ = if aktiv {
                    HandelseTyp::Aktiverad
                } else {
                    HandelseTyp::Inaktiverad
                };
                insert_event(conn, typ, nummer, &[], utfor).await?;
                read_changed(conn, nummer).await
            })
            .await?;
        log_andrat(user, id, &andrat);
        Ok(andrat)
    }

    /// Tar bort leverantören med betalkontona och historiken, och svarar med den som den var. Kvar
    /// blir händelsen "borttagen" (krav V17). Väntar ett förslag om den tas den inte bort.
    pub async fn remove(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: i64,
    ) -> Result<Leverantor, Error> {
        let leverantor = self
            .write(user, id, async |conn, utfor| {
                let leverantor = find(conn, nummer).await?.ok_or(Error::Gone)?;
                if forslag::vantar(conn, nummer).await? {
                    return Err(Error::ForslagVantar);
                }
                delete(conn, nummer, utfor).await?;
                Ok(leverantor)
            })
            .await?;
        log(user, id, HandelseTyp::Borttagen, nummer);
        Ok(leverantor)
    }

    /// Kör `f` i en transaktion med `BEGIN IMMEDIATE` i företagets fil, som stängs efteråt. Ger
    /// `f` ett fel ändras inget (krav V21).
    async fn write<T>(
        &self,
        user: UserId,
        id: &OrganisationId,
        f: impl AsyncFnOnce(&mut SqliteConnection, &Utfor<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.write_from(user, id, None, f).await
    }

    /// Som [`Self::write`], för en ändring som kommer från ett förslag, med förslagets egna fel.
    async fn write_from<T, E: From<Error>>(
        &self,
        user: UserId,
        id: &OrganisationId,
        forslag_id: Option<i64>,
        f: impl AsyncFnOnce(&mut SqliteConnection, &Utfor<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let user_name = kontoplan::user_name(&self.db, user)
            .await
            .map_err(Error::from)?;
        let (_, mut conn) = self.open(user, id).await?;
        let result = async {
            let mut tx = conn
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(Error::from)?;
            let at = db_time(self.clock.now_seconds());
            let utfor = Utfor {
                at: &at,
                user,
                user_name: &user_name,
                forslag_id,
            };
            let svar = f(&mut tx, &utfor).await?;
            tx.commit().await.map_err(Error::from)?;
            Ok(svar)
        }
        .await;
        close(conn).await;
        result
    }

    /// Företaget och dess fil genom användarens koppling (krav V21).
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

/// Loggar en ändring med typen och leverantörsnumret, utan uppgifterna (krav H8).
fn log(user: UserId, id: &OrganisationId, typ: HandelseTyp, nummer: i64) {
    info!(
        user_id = user.0,
        organisation_id = %id,
        typ = typ.as_str(),
        nummer,
        "leverantören är ändrad"
    );
}

fn log_andrat(user: UserId, id: &OrganisationId, andrat: &Andrat) {
    if let Andrat::Changed {
        leverantor,
        handelse,
    } = andrat
    {
        log(user, id, handelse.typ, leverantor.nummer);
    }
}

/// Läser och prövar alla uppgifter på en gång (krav V4–V9, V14, V15 och W91). En uppgift med fel
/// saknas bland värdena. Numren prövas mot landets regler, och bara när landet går att använda.
fn parse(uppgifter: &Uppgifter) -> (Varden, FieldErrors) {
    let mut varden = Varden::new();
    let mut errors = FieldErrors::default();
    let mut add = |uppgift, varde: Option<String>| {
        if let Some(varde) = varde {
            varden.insert(uppgift, varde);
        }
    };
    let land = uppgifter.land.trim();
    match parse_namn(&uppgifter.namn) {
        Ok(namn) => add(Uppgift::Namn, Some(namn)),
        Err(error) => errors.namn = Some(error),
    }
    if land::land(land).is_some() {
        add(Uppgift::Land, Some(land.to_owned()));
        match parse_organisationsnummer(land, &uppgifter.organisationsnummer) {
            Ok(nummer) => add(Uppgift::Organisationsnummer, nummer),
            Err(error) => {
                errors.organisationsnummer = Some(OrganisationsnummerProblem::Invalid(error));
            }
        }
        match parse_momsregistreringsnummer(land, &uppgifter.momsregistreringsnummer) {
            Ok(nummer) => add(Uppgift::Momsregistreringsnummer, nummer),
            Err(error) => errors.momsregistreringsnummer = Some(error),
        }
    } else {
        errors.land = Some(LandError);
    }
    // En webbläsare skickar radbrytningarna i en textarea som CR LF.
    let adress = uppgifter.adress.replace("\r\n", "\n").replace('\r', "\n");
    match parse_text(&adress, ADRESS_MAX, true) {
        Ok(adress) => add(Uppgift::Adress, adress),
        Err(error) => errors.adress = Some(error),
    }
    match parse_text(&uppgifter.postnummer, POSTNUMMER_MAX, false) {
        Ok(postnummer) => add(Uppgift::Postnummer, postnummer),
        Err(error) => errors.postnummer = Some(error),
    }
    match parse_text(&uppgifter.ort, ORT_MAX, false) {
        Ok(ort) => add(Uppgift::Ort, ort),
        Err(error) => errors.ort = Some(error),
    }
    match parse_epost(&uppgifter.epost) {
        Ok(epost) => add(Uppgift::Epost, epost),
        Err(error) => errors.epost = Some(error),
    }
    match parse_betalningsvillkor(&uppgifter.betalningsvillkor) {
        Ok(dagar) => add(
            Uppgift::Betalningsvillkor,
            dagar.map(|dagar| dagar.to_string()),
        ),
        Err(error) => errors.betalningsvillkor = Some(error),
    }
    (varden, errors)
}

/// En valfri text utan blanksteg runt om, med högst `max` tecken (krav V14).
fn parse_text(input: &str, max: usize, radbrytningar: bool) -> Result<Option<String>, TextError> {
    let text = input.trim();
    if text.chars().count() > max {
        return Err(TextError::TooLong);
    }
    if text.chars().any(|c| {
        (c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) && !(radbrytningar && c == '\n')
    }) {
        return Err(TextError::Styrtecken);
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

/// E-postadressen enligt samma regel som användarens (krav V14). Styrtecken, som CHECK i filen
/// nekar, godtas inte heller.
fn parse_epost(input: &str) -> Result<Option<String>, EpostError> {
    if input.trim().is_empty() {
        return Ok(None);
    }
    let epost = Email::parse(input).map_err(|_| EpostError)?;
    if epost.as_str().chars().any(char::is_control) {
        return Err(EpostError);
    }
    Ok(Some(epost.as_str().to_owned()))
}

/// Betalningsvillkoret, 0–365 dagar (krav V15).
fn parse_betalningsvillkor(input: &str) -> Result<Option<u16>, BetalningsvillkorError> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    // `parse` godtar också ett plustecken.
    if !input.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(BetalningsvillkorError);
    }
    match input.parse() {
        Ok(dagar @ 0..=BETALNINGSVILLKOR_MAX) => Ok(Some(dagar)),
        _ => Err(BetalningsvillkorError),
    }
}

/// Lägger till felet när en annan leverantör än `egen` har samma land och organisationsnummer
/// (krav V8).
async fn check_unique(
    conn: &mut SqliteConnection,
    egen: Option<i64>,
    varden: &Varden,
    errors: &mut FieldErrors,
) -> Result<(), Error> {
    let (Some(land), Some(organisationsnummer)) = (
        varden.get(&Uppgift::Land),
        varden.get(&Uppgift::Organisationsnummer),
    ) else {
        return Ok(());
    };
    let row: Option<(i64, String, bool)> = sqlx::query_as(
        "SELECT nummer, namn, aktiv FROM leverantor
         WHERE land = ? AND organisationsnummer = ? AND nummer IS NOT ?",
    )
    .bind(land)
    .bind(organisationsnummer)
    .bind(egen)
    .fetch_optional(conn)
    .await?;
    if let Some((nummer, namn, aktiv)) = row {
        errors.organisationsnummer = Some(OrganisationsnummerProblem::Exists {
            nummer,
            namn,
            aktiv,
        });
    }
    Ok(())
}

/// Ändringarna mellan två uppsättningar värden, i uppgifternas ordning.
fn diff(fore: &Varden, efter: &Varden) -> Vec<Andring> {
    Uppgift::ALLA
        .into_iter()
        .filter(|uppgift| fore.get(uppgift) != efter.get(uppgift))
        .map(|uppgift| Andring::Uppgift {
            uppgift,
            fore: varde(fore, uppgift),
            efter: varde(efter, uppgift),
        })
        .collect()
}

/// Uppgiften så som den är sparad och visas, med landet bland samma värden.
fn varde(varden: &Varden, uppgift: Uppgift) -> Option<Varde> {
    let sparat = varden.get(&uppgift)?;
    let land = varden.get(&Uppgift::Land).map_or("", String::as_str);
    Some(Varde {
        sparat: sparat.clone(),
        visat: visa(uppgift, land, sparat),
    })
}

/// Vad som har ändrats i uppgifterna sedan händelsen `sedan`, eller `None` när användarens ändring
/// går att spara (krav V19 och W93).
///
/// Värdet när sidan öppnades är värdet före den första ändringen efter `sedan`. En uppgift som har
/// ändrats fram och tillbaka räknas också som ändrad, fast värdet är detsamma som då.
fn konflikt(
    leverantor: &Leverantor,
    historik: &[Handelse],
    sedan: i64,
    uppgifter: &Uppgifter,
) -> Result<Option<Konflikt>, Error> {
    let senaste = historik
        .first()
        .ok_or_else(|| Error::Corrupt("en leverantör utan händelser".to_owned()))?;
    let konflikt = |av, falt| Konflikt {
        leverantor: leverantor.clone(),
        handelse: senaste.id,
        av,
        falt,
    };
    // Ett id som inte hör till leverantören räknas som en ändring.
    if !historik.iter().any(|handelse| handelse.id == sedan) {
        return Ok(Some(konflikt(None, Vec::new())));
    }
    let nu = leverantor.varden();
    let mut da = nu.clone();
    let mut andrade: BTreeMap<Uppgift, &Handelse> = BTreeMap::new();
    // Den senaste först, så att den första ändringen skriver värdet före sist.
    for handelse in historik.iter().take_while(|handelse| handelse.id > sedan) {
        for andring in &handelse.andringar {
            if let Andring::Uppgift { uppgift, fore, .. } = andring {
                match fore {
                    Some(fore) => da.insert(*uppgift, fore.sparat.clone()),
                    None => da.remove(uppgift),
                };
                andrade.entry(*uppgift).or_insert(handelse);
            }
        }
    }
    let Some(sist) = andrade.values().max_by_key(|handelse| handelse.id) else {
        return Ok(None);
    };
    let av = sist.av.clone();

    let (skrivet, errors) = parse(uppgifter);
    // Har användaren bytt land läses numren också med landet som sidan öppnades med, så att ett
    // orört nummer inte räknas som ändrat.
    let (orort, orort_errors) = parse(&Uppgifter {
        land: da[&Uppgift::Land].clone(),
        ..uppgifter.clone()
    });
    let samtidigt = |uppgift: Uppgift| {
        let orord = uppgift != Uppgift::Land
            && !orort_errors.has(uppgift)
            && orort.get(&uppgift) == da.get(&uppgift);
        if orord {
            Samtidigt::BaraAndra
        } else if errors.has(uppgift) {
            Samtidigt::Olika
        } else if skrivet.get(&uppgift) == da.get(&uppgift) {
            Samtidigt::BaraAndra
        } else if skrivet.get(&uppgift) == nu.get(&uppgift) {
            Samtidigt::Samma
        } else {
            Samtidigt::Olika
        }
    };
    let falt = andrade
        .into_iter()
        .map(|(uppgift, handelse)| AndradUppgift {
            uppgift,
            av: handelse.av.clone(),
            fore: varde(&da, uppgift),
            efter: varde(&nu, uppgift),
            samtidigt: samtidigt(uppgift),
        })
        .collect();
    Ok(Some(konflikt(Some(av), falt)))
}

/// Registrerar leverantören och skriver händelsen med alla ifyllda uppgifter och betalkontona, där
/// det första blir förvalt.
async fn insert(
    conn: &mut SqliteConnection,
    varden: &Varden,
    betalkonton: &[NyttBetalkonto],
    utfor: &Utfor<'_>,
) -> Result<Registrerad, Error> {
    // Händelserna har alla nummer som har använts, också de borttagnas (krav V3).
    let nummer: i64 =
        sqlx::query_scalar("SELECT coalesce(max(nummer), 0) + 1 FROM leverantorhandelse")
            .fetch_one(&mut *conn)
            .await?;
    // STRICT gör om betalningsvillkoret till ett heltal.
    sqlx::query(
        "INSERT INTO leverantor (nummer, namn, land, organisationsnummer, momsregistreringsnummer,
                                 adress, postnummer, ort, epost, betalningsvillkor, aktiv)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1)",
    )
    .bind(nummer)
    .bind(varden.get(&Uppgift::Namn))
    .bind(varden.get(&Uppgift::Land))
    .bind(varden.get(&Uppgift::Organisationsnummer))
    .bind(varden.get(&Uppgift::Momsregistreringsnummer))
    .bind(varden.get(&Uppgift::Adress))
    .bind(varden.get(&Uppgift::Postnummer))
    .bind(varden.get(&Uppgift::Ort))
    .bind(varden.get(&Uppgift::Epost))
    .bind(varden.get(&Uppgift::Betalningsvillkor))
    .execute(&mut *conn)
    .await?;
    let mut andringar = diff(&Varden::new(), varden);
    for nytt in betalkonton {
        let befintliga = lasta_konton(conn, nummer).await?;
        andringar.extend(betalkonto::insert(conn, nummer, &befintliga, None, nytt, false).await?);
    }
    insert_event(conn, HandelseTyp::Registrerad, nummer, &andringar, utfor).await?;
    let (leverantor, handelse) = read_latest(conn, nummer).await?;
    let namn = leverantor.namn.to_lowercase();
    let andra: Vec<(i64, String)> =
        sqlx::query_as("SELECT nummer, namn FROM leverantor WHERE nummer <> ? ORDER BY nummer")
            .bind(nummer)
            .fetch_all(conn)
            .await?;
    Ok(Registrerad {
        samma_namn: andra
            .into_iter()
            .find(|(_, annat)| annat.to_lowercase() == namn)
            .map(|(nummer, _)| nummer),
        leverantor,
        handelse,
    })
}

/// Skriver uppgifterna och svarar med det som ändrades, utan händelsen.
async fn update(
    conn: &mut SqliteConnection,
    leverantor: &Leverantor,
    varden: &Varden,
) -> Result<Vec<Andring>, Error> {
    let andringar = diff(&leverantor.varden(), varden);
    if !andringar.is_empty() {
        sqlx::query(
            "UPDATE leverantor
             SET namn = ?, land = ?, organisationsnummer = ?, momsregistreringsnummer = ?,
                 adress = ?, postnummer = ?, ort = ?, epost = ?, betalningsvillkor = ?
             WHERE nummer = ?",
        )
        .bind(varden.get(&Uppgift::Namn))
        .bind(varden.get(&Uppgift::Land))
        .bind(varden.get(&Uppgift::Organisationsnummer))
        .bind(varden.get(&Uppgift::Momsregistreringsnummer))
        .bind(varden.get(&Uppgift::Adress))
        .bind(varden.get(&Uppgift::Postnummer))
        .bind(varden.get(&Uppgift::Ort))
        .bind(varden.get(&Uppgift::Epost))
        .bind(varden.get(&Uppgift::Betalningsvillkor))
        .bind(leverantor.nummer)
        .execute(conn)
        .await?;
    }
    Ok(andringar)
}

/// Raderar leverantören och innehållet i förslagen om den, i den ordning som triggrarna i 0004
/// kräver, och skriver "borttagen" sist (krav V17, G17 och D32). Inget av förslagen får vänta.
async fn delete(conn: &mut SqliteConnection, nummer: i64, utfor: &Utfor<'_>) -> Result<(), Error> {
    for statement in [
        "DELETE FROM leverantor_betalkonto WHERE leverantor = ?",
        "DELETE FROM leverantor WHERE nummer = ?",
        "DELETE FROM leverantorhandelse_falt
         WHERE handelse_id IN (SELECT id FROM leverantorhandelse WHERE nummer = ?)",
        "DELETE FROM leverantorhandelse WHERE nummer = ?",
        // Innehållet i förslagen om leverantören (krav G17).
        "DELETE FROM leverantorforslag_falt
         WHERE forslag_id IN (SELECT id FROM leverantorforslag WHERE nummer = ?)",
        "UPDATE leverantorforslag SET motivering = NULL WHERE nummer = ?",
    ] {
        sqlx::query(statement)
            .bind(nummer)
            .execute(&mut *conn)
            .await?;
    }
    insert_event(conn, HandelseTyp::Borttagen, nummer, &[], utfor).await
}

/// Skriver händelsen "ändrad" och svarar med leverantören som den blev. Utan ändringar skrivs
/// ingen händelse (krav H7).
async fn finish(
    conn: &mut SqliteConnection,
    leverantor: Leverantor,
    andringar: Vec<Andring>,
    utfor: &Utfor<'_>,
) -> Result<Andrat, Error> {
    if andringar.is_empty() {
        return Ok(Andrat::Unchanged(leverantor));
    }
    let nummer = leverantor.nummer;
    insert_event(conn, HandelseTyp::Andrad, nummer, &andringar, utfor).await?;
    read_changed(conn, nummer).await
}

async fn insert_event(
    conn: &mut SqliteConnection,
    typ: HandelseTyp,
    nummer: i64,
    andringar: &[Andring],
    utfor: &Utfor<'_>,
) -> Result<(), Error> {
    let handelse = sqlx::query(
        "INSERT INTO leverantorhandelse (typ, nummer, forslag_id, at, user_id, user_name)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(typ.as_str())
    .bind(nummer)
    .bind(utfor.forslag_id)
    .bind(utfor.at)
    .bind(utfor.user.0)
    .bind(utfor.user_name)
    .execute(&mut *conn)
    .await?
    .last_insert_rowid();
    for (ordning, andring) in (1_i64..).zip(andringar) {
        let sparat = |varde: &Option<Varde>| varde.as_ref().map(|varde| varde.sparat.clone());
        let (falt, varden, konton, forvalt) = match andring {
            Andring::Uppgift {
                uppgift,
                fore,
                efter,
            } => (
                uppgift.as_str(),
                [sparat(fore), sparat(efter)],
                [None, None],
                None,
            ),
            Andring::BetalkontoTillagt(konto) => (
                "betalkonto_tillagt",
                [None, Some(konto.nummer.clone())],
                [None, Some(konto)],
                Some(konto.forvalt),
            ),
            Andring::BetalkontoBorttaget(konto) => (
                "betalkonto_borttaget",
                [Some(konto.nummer.clone()), None],
                [Some(konto), None],
                Some(konto.forvalt),
            ),
            Andring::ForvaltBetalkonto { fore, efter } => (
                "betalkonto_forvalt",
                [Some(fore.nummer.clone()), Some(efter.nummer.clone())],
                [Some(fore), Some(efter)],
                None,
            ),
        };
        let mut query = sqlx::query(
            "INSERT INTO leverantorhandelse_falt
                 (handelse_id, ordning, falt, forvalt,
                  fore, fore_id, fore_sort, fore_clearingnummer, fore_bic,
                  efter, efter_id, efter_sort, efter_clearingnummer, efter_bic)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(handelse)
        .bind(ordning)
        .bind(falt)
        .bind(forvalt);
        for (varde, konto) in varden.into_iter().zip(konton) {
            query = query
                .bind(varde)
                .bind(konto.map(|konto| konto.id))
                .bind(konto.map(|konto| konto.sort.as_str()))
                .bind(konto.and_then(|konto| konto.clearingnummer.clone()))
                .bind(konto.and_then(|konto| konto.bic.clone()));
        }
        query.execute(&mut *conn).await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct LeverantorRow {
    nummer: i64,
    namn: String,
    land: String,
    organisationsnummer: Option<String>,
    momsregistreringsnummer: Option<String>,
    adress: Option<String>,
    postnummer: Option<String>,
    ort: Option<String>,
    epost: Option<String>,
    betalningsvillkor: Option<u16>,
    aktiv: bool,
}

impl LeverantorRow {
    fn with(self, betalkonton: Vec<Betalkonto>) -> Leverantor {
        Leverantor {
            nummer: self.nummer,
            namn: self.namn,
            land: self.land,
            organisationsnummer: self.organisationsnummer,
            momsregistreringsnummer: self.momsregistreringsnummer,
            adress: self.adress,
            postnummer: self.postnummer,
            ort: self.ort,
            epost: self.epost,
            betalningsvillkor: self.betalningsvillkor,
            aktiv: self.aktiv,
            betalkonton,
        }
    }
}

const LEVERANTOR_SELECT: &str =
    "SELECT nummer, namn, land, organisationsnummer, momsregistreringsnummer, adress, postnummer,
            ort, epost, betalningsvillkor, aktiv
     FROM leverantor";

/// Leverantören med numret, om den finns.
async fn find(conn: &mut SqliteConnection, nummer: i64) -> Result<Option<Leverantor>, Error> {
    let row: Option<LeverantorRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{LEVERANTOR_SELECT} WHERE nummer = ?"
    )))
    .bind(nummer)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    Ok(Some(row.with(lasta_konton(conn, nummer).await?)))
}

/// Leverantörens betalkonton som de är nu, det förvalda först.
async fn lasta_konton(conn: &mut SqliteConnection, nummer: i64) -> Result<Vec<Betalkonto>, Error> {
    let konton = betalkonto::read(conn, Some(nummer)).await?;
    Ok(konton.into_iter().map(|(_, konto)| konto).collect())
}

/// Alla leverantörer, sorterade på nummer.
async fn alla(conn: &mut SqliteConnection) -> Result<Vec<Leverantor>, Error> {
    let rows: Vec<LeverantorRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{LEVERANTOR_SELECT} ORDER BY nummer"
    )))
    .fetch_all(&mut *conn)
    .await?;
    let mut betalkonton: BTreeMap<i64, Vec<Betalkonto>> = BTreeMap::new();
    for (nummer, konto) in betalkonto::read(conn, None).await? {
        betalkonton.entry(nummer).or_default().push(konto);
    }
    Ok(rows
        .into_iter()
        .map(|row| {
            let konton = betalkonton.remove(&row.nummer).unwrap_or_default();
            row.with(konton)
        })
        .collect())
}

/// Leverantören och dess senaste händelse, efter en ändring.
async fn read_latest(
    conn: &mut SqliteConnection,
    nummer: i64,
) -> Result<(Leverantor, Handelse), Error> {
    let leverantor = find(conn, nummer).await?;
    let handelse = historik(conn, nummer).await?.into_iter().next();
    leverantor
        .zip(handelse)
        .ok_or_else(|| Error::Corrupt(format!("ingen leverantör {nummer} efter ändringen")))
}

async fn read_changed(conn: &mut SqliteConnection, nummer: i64) -> Result<Andrat, Error> {
    let (leverantor, handelse) = read_latest(conn, nummer).await?;
    Ok(Andrat::Changed {
        leverantor,
        handelse,
    })
}

#[derive(sqlx::FromRow)]
struct HandelseRow {
    id: i64,
    typ: String,
    at: String,
    user_id: i64,
    user_name: String,
    forslag_id: Option<i64>,
    program: Option<String>,
}

#[derive(sqlx::FromRow)]
struct FaltRow {
    handelse_id: i64,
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

/// Leverantörens händelser med den senaste först (krav H7 och W94).
async fn historik(conn: &mut SqliteConnection, nummer: i64) -> Result<Vec<Handelse>, Error> {
    let rows: Vec<HandelseRow> = sqlx::query_as(
        "SELECT h.id, h.typ, h.at, h.user_id, h.user_name, h.forslag_id, f.client_name AS program
         FROM leverantorhandelse AS h
         LEFT JOIN leverantorforslag AS f ON f.id = h.forslag_id
         WHERE h.nummer = ? ORDER BY h.id",
    )
    .bind(nummer)
    .fetch_all(&mut *conn)
    .await?;
    let falt: Vec<FaltRow> = sqlx::query_as(
        "SELECT f.* FROM leverantorhandelse_falt AS f
         JOIN leverantorhandelse AS h ON h.id = f.handelse_id
         WHERE h.nummer = ? ORDER BY f.handelse_id, f.ordning",
    )
    .bind(nummer)
    .fetch_all(conn)
    .await?;
    let mut falt = falt.into_iter().peekable();
    // Värdena efter varje händelse, från den första. De behövs för landet, som avgör hur
    // organisationsnumret visas.
    let mut varden = Varden::new();
    let mut historik = Vec::with_capacity(rows.len());
    for row in rows {
        let typ = HandelseTyp::ALLA
            .into_iter()
            .find(|typ| typ.as_str() == row.typ)
            .ok_or_else(|| Error::Corrupt(format!("en okänd händelse {:?}", row.typ)))?;
        let fore = varden.clone();
        let mut uppgifter = Vec::new();
        let mut konton = Vec::new();
        while let Some(falt) = falt.next_if(|falt| falt.handelse_id == row.id) {
            match Uppgift::parse(&falt.falt) {
                Some(uppgift) => {
                    match falt.efter {
                        Some(efter) => varden.insert(uppgift, efter),
                        None => varden.remove(&uppgift),
                    };
                    uppgifter.push(uppgift);
                }
                None => konton.push(falt.betalkonto()?),
            }
        }
        let andringar = uppgifter
            .into_iter()
            .map(|uppgift| Andring::Uppgift {
                uppgift,
                fore: varde(&fore, uppgift),
                efter: varde(&varden, uppgift),
            })
            .chain(konton)
            .collect();
        historik.push(Handelse {
            id: row.id,
            typ,
            at: parse_time(&row.at)?,
            av: Anvandare {
                id: UserId(row.user_id),
                namn: row.user_name,
            },
            forslag: row.forslag_id.map(|id| FranForslag {
                id,
                program: row.program,
            }),
            andringar,
        });
    }
    historik.reverse();
    Ok(historik)
}

impl FaltRow {
    /// Raden för ett betalkonto som lades till, togs bort eller blev förvalt.
    fn betalkonto(self) -> Result<Andring, Error> {
        let corrupt = || Error::Corrupt(format!("ett okänt fält {:?}", self.falt));
        let konto = |id: Option<i64>,
                     sort: Option<String>,
                     nummer: Option<String>,
                     clearingnummer: Option<String>,
                     bic: Option<String>,
                     forvalt: bool| {
            Some(Betalkonto {
                id: id?,
                sort: Sort::parse(&sort?)?,
                nummer: nummer?,
                clearingnummer,
                bic,
                forvalt,
            })
        };
        // Den som byttes ut är inte förvald längre, och den som ersatte den är det.
        let fore = konto(
            self.fore_id,
            self.fore_sort,
            self.fore,
            self.fore_clearingnummer,
            self.fore_bic,
            self.forvalt.unwrap_or(false),
        );
        let efter = konto(
            self.efter_id,
            self.efter_sort,
            self.efter,
            self.efter_clearingnummer,
            self.efter_bic,
            self.forvalt.unwrap_or(true),
        );
        match (self.falt.as_str(), fore, efter) {
            ("betalkonto_tillagt", None, Some(konto)) => Ok(Andring::BetalkontoTillagt(konto)),
            ("betalkonto_borttaget", Some(konto), None) => Ok(Andring::BetalkontoBorttaget(konto)),
            ("betalkonto_forvalt", Some(fore), Some(efter)) => {
                Ok(Andring::ForvaltBetalkonto { fore, efter })
            }
            _ => Err(corrupt()),
        }
    }
}

/// Sökordet i listan (krav S37).
struct Sokning {
    /// Utan blanksteg runt om och i gemener, mot namnet.
    text: String,
    /// Utan blanksteg och bindestreck och i versaler, mot numren.
    nummer: String,
    /// Om ett nummer som är ett personnummer kan ge en träff.
    personnummer: bool,
}

impl Sokning {
    fn new(sok: &str, personnummer: bool) -> Self {
        Self {
            text: sok.trim().to_lowercase(),
            nummer: utan_skiljetecken(sok),
            personnummer,
        }
    }

    /// En del av namnet, leverantörsnumret eller början av ett av de andra numren. Ett bankkonto
    /// börjar med clearingnumret, som det visas.
    fn matches(&self, leverantor: &Leverantor) -> bool {
        if leverantor.namn.to_lowercase().contains(&self.text) {
            return true;
        }
        if self.nummer.is_empty() {
            return false;
        }
        let borjar = |nummer: &str| utan_skiljetecken(nummer).starts_with(&self.nummer);
        leverantor.nummer.to_string() == self.nummer
            || [
                Uppgift::Organisationsnummer,
                Uppgift::Momsregistreringsnummer,
            ]
            .into_iter()
            .filter(|uppgift| self.personnummer || !leverantor.is_personnummer(*uppgift))
            .filter_map(|uppgift| leverantor.sparat(uppgift))
            .any(|nummer| borjar(&nummer))
            || leverantor
                .betalkonton
                .iter()
                .filter(|konto| self.personnummer || !konto.is_personnummer())
                .any(|konto| borjar(&konto.visat()))
    }
}

fn utan_skiljetecken(text: &str) -> String {
    text.chars()
        .map(nummer::bindestreck)
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_uppercase)
        .collect()
}
