//! Räkenskapsåren i webben: kortet på företagets sida, formuläret för det första året, felen
//! och server functions (spec 005).

use leptos::prelude::*;
use serde::{Deserialize, Serialize};

#[cfg(feature = "ssr")]
mod server;
#[cfg(feature = "ssr")]
pub use server::{FirstOutcome, NOTICE_COOKIE, add_first, notice_cookie};

/// Fältens namn i formuläret, som också är nycklarna i ett POST utan JavaScript (krav W59).
pub const FORM_FIELD: &str = "foretagsform";
pub const SVAR_FIELD: &str = "svar";
pub const FORSTA_FIELD: &str = "forsta";
pub const START_FIELD: &str = "start";
pub const SLUT_FIELD: &str = "slut";
/// Id för den första radioknappen i frågan, som får fokus vid fel (krav W61).
pub const SVAR_JA: &str = "svar-ja";

/// Företagsformerna i ordningen i E1, med värde och text, och frågan för de som har den.
pub const FORMS: [(&str, &str); 9] = [
    ("aktiebolag", "Aktiebolag"),
    ("handelsbolag", "Handelsbolag"),
    ("kommanditbolag", "Kommanditbolag"),
    ("ekonomisk_forening", "Ekonomisk förening"),
    ("bostadsrattsforening", "Bostadsrättsförening"),
    ("ideell_forening", "Ideell förening"),
    ("stiftelse", "Stiftelse"),
    ("samfallighetsforening", "Samfällighetsförening"),
    ("annan_juridisk_person", "Annan juridisk person"),
];

/// Frågan om kalenderår för formen, med hjälptexten (krav E3, E4 och W60). Samma texter som
/// i `maya-core`, som ett test i servern jämför med.
pub fn question(form: &str) -> Option<(&'static str, &'static str)> {
    const PERSON: &str =
        "Ska en fysisk person beskattas för hela eller en del av bolagets inkomst?";
    const PERSON_HINT: &str = "Svarar du ja måste räkenskapsåret vara kalenderår.";
    const DELAGARE_HINT: &str = "Det gäller de flesta vägsamfälligheter, gemensamhetsanläggningar, \
                                 viltvårdsområden och fiskevårdsområden. Svarar du ja måste \
                                 räkenskapsåret vara kalenderår.";
    match form {
        "handelsbolag" | "kommanditbolag" => Some((PERSON, PERSON_HINT)),
        "samfallighetsforening" => Some((
            "Är samfälligheten delägarbeskattad, så att delägarna tar upp sin del av intäkterna \
             och kostnaderna i sina egna deklarationer?",
            DELAGARE_HINT,
        )),
        "annan_juridisk_person" => Some((
            "Förvaltar den juridiska personen en samfällighet där delägarna, inte den själv, \
             beskattas för inkomsterna?",
            DELAGARE_HINT,
        )),
        _ => None,
    }
}

/// Rubriken över frågan utan JavaScript, när den alltid visas (krav W60).
pub const QUESTION_HEADING: &str =
    "Bara för handelsbolag, kommanditbolag, samfällighetsföreningar och andra juridiska personer";

/// Fel under Startdatum (krav W61).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartError {
    Missing,
    Format,
    NotFirstOfMonth,
    /// Utanför gränserna i Y5, med den sista dagen som godtas, till exempel `2027-12-22`.
    OutOfRange {
        latest: String,
    },
}

/// Fel under Slutdatum. Fel om årets längd och om kalenderår står här (krav W61).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndError {
    Missing,
    Format,
    NotLastOfMonth,
    NotAfterStart,
    TooLong,
    NotTwelveMonths,
    NotDecember,
}

const FORMAT: &str = "Skriv datumet som ÅÅÅÅ-MM-DD, till exempel 2026-01-01.";

impl StartError {
    pub fn text(&self) -> String {
        match self {
            Self::Missing => "Skriv startdatum.".to_owned(),
            Self::Format => FORMAT.to_owned(),
            Self::NotFirstOfMonth => "Ett räkenskapsår börjar den första dagen i en månad. Kryssa i rutan om företaget startade den här dagen.".to_owned(),
            Self::OutOfRange { latest } => {
                format!("Startdatum ska vara mellan 2000-01-01 och {latest}.")
            }
        }
    }
}

impl EndError {
    pub fn text(self) -> &'static str {
        match self {
            Self::Missing => "Skriv slutdatum.",
            Self::Format => FORMAT,
            Self::NotLastOfMonth => "Ett räkenskapsår slutar den sista dagen i en månad.",
            Self::NotAfterStart => "Slutdatum ska vara efter startdatum.",
            Self::TooLong => "Företagets första räkenskapsår får vara högst arton månader.",
            Self::NotTwelveMonths => {
                "Räkenskapsåret ska vara tolv månader. Kryssa i rutan om det är företagets första räkenskapsår."
            }
            Self::NotDecember => "Räkenskapsåret måste sluta den 31 december.",
        }
    }
}

pub const FORM_MISSING: &str = "Välj företagsform.";
pub const SVAR_MISSING: &str = "Välj Ja eller Nej.";

/// Felen i formuläret. Alla fält kontrolleras på en gång (krav W61).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearErrors {
    pub form: bool,
    pub svar: bool,
    pub start: Option<StartError>,
    pub slut: Option<EndError>,
}

impl YearErrors {
    pub fn is_empty(&self) -> bool {
        !self.form && !self.svar && self.start.is_none() && self.slut.is_none()
    }

    /// Id för det första fältet med fel, som får fokus.
    pub fn first_field(&self) -> Option<&'static str> {
        if self.form {
            Some(FORM_FIELD)
        } else if self.svar {
            Some(SVAR_JA)
        } else if self.start.is_some() {
            Some(START_FIELD)
        } else if self.slut.is_some() {
            Some(SLUT_FIELD)
        } else {
            None
        }
    }
}

/// Det som formuläret skickar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearInput {
    pub foretagsform: String,
    /// `ja`, `nej` eller tomt.
    pub svar: String,
    pub forsta: bool,
    pub start: String,
    pub slut: String,
}

/// Ett formulär som skickades utan JavaScript och kom tillbaka med fel (krav S25). Servern
/// lägger det i Leptos context, och sidan tar med det i datan för hydrering.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedYear {
    pub input: YearInput,
    pub errors: YearErrors,
    /// Året gick inte att spara av ett annat skäl än fälten.
    pub failed: bool,
}

/// Formuläret som servern fick, om sidan renderas som svar på ett POST.
pub fn posted_year() -> Option<PostedYear> {
    #[cfg(feature = "ssr")]
    {
        leptos::prelude::use_context::<PostedYear>()
    }
    #[cfg(not(feature = "ssr"))]
    {
        None
    }
}

/// Sidan "Lägg till räkenskapsår" (krav W59).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewYearPage {
    Form(NewYearView),
    /// Företaget har redan ett räkenskapsår, och sidan leder till företagets sida (krav S24).
    HasYear {
        id: String,
    },
    NotFound,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewYearView {
    pub id: String,
    pub name: String,
    /// Som `556677-8899`.
    pub organisationsnummer: String,
    /// Den sparade formen, förvald enligt E6.
    pub saved_form: Option<String>,
    pub saved_svar: Option<bool>,
}

/// Ett år i kortet "Räkenskapsår" (krav W57). Hela raden är nyckeln i tabellen, så att en
/// rad som har ändrats ritas om.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct YearView {
    /// Som `2026-07-01`, det som webbläsaren skickar för att stänga eller ta bort året.
    pub start: String,
    /// Som `2026-07-01 – 2027-06-30`.
    pub period: String,
    /// "Pågår", "Har tagit slut" eller "Har inte börjat", och "Företagets första
    /// räkenskapsår".
    pub comments: Vec<String>,
    /// "<dag> av <namn>" för ett stängt år.
    pub stangt: Option<String>,
    pub close: CloseButton,
    pub can_remove: bool,
}

/// Knappen "Stäng året" på raden (krav W57 och W63).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CloseButton {
    None,
    Active,
    /// Året har tagit slut, men ett äldre år är öppet.
    Inactive,
}

/// Nästa år i kortets fot (krav W62).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NextYear {
    Possible {
        period: String,
    },
    /// Det senaste året har inte börjat. Nästa går att lägga till från `start`.
    NotYet {
        start: String,
    },
}

/// Kortet "Räkenskapsår" och raderna i Företagsuppgifter (krav W56–W58).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RakenskapsarView {
    /// "Aktiebolag", eller "Inte angiven" när ingen form är sparad.
    pub foretagsform: String,
    /// Enligt Y13, eller "Inget räkenskapsår än".
    pub rakenskapsar: String,
    /// Det senaste året först.
    pub years: Vec<YearView>,
    /// `None` utan år.
    pub next: Option<NextYear>,
    /// Det första året lades just till, och sidan visar beskedet med perioden (krav W69).
    pub just_added: Option<String>,
}

/// Hur en ändring i kortet gick (krav W62–W65).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    Done {
        period: String,
    },
    /// Nästa år fanns redan (krav W62).
    AlreadyExists,
    /// Servern avvisade ändringen, eftersom något har ändrats sedan sidan öppnades.
    Changed,
}

/// Svaret på formuläret med JavaScript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FirstYear {
    Added {
        id: String,
    },
    Invalid(YearErrors),
    /// Företaget har redan ett år. Sidan går till företagets sida.
    HasYear {
        id: String,
    },
}

/// Kortet och raderna för ett företag som användaren är kopplad till. `None` som för
/// `organisation`, så att företaget och kortet ger samma svar (krav S17 och Y11).
#[server(prefix = "/api", endpoint = "rakenskapsar", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn rakenskapsar(id: String) -> Result<Option<RakenskapsarView>, ServerFnError> {
    server::rakenskapsar(id).await
}

/// Sidan "Lägg till räkenskapsår".
#[server(prefix = "/api", endpoint = "new_rakenskapsar", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn new_rakenskapsar(id: String) -> Result<NewYearPage, ServerFnError> {
    server::new_rakenskapsar(id).await
}

/// Lägger till det första året från formuläret med JavaScript.
#[server(prefix = "/api", endpoint = "add_first_rakenskapsar", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn add_first_rakenskapsar(
    id: String,
    input: YearInput,
) -> Result<FirstYear, ServerFnError> {
    server::add_first_rakenskapsar(id, input).await
}

/// Lägger till året efter det som börjar `start`, det senaste som sidan visar (krav S26).
#[server(prefix = "/api", endpoint = "add_next_rakenskapsar", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn add_next_rakenskapsar(id: String, start: String) -> Result<Change, ServerFnError> {
    server::add_next(id, start).await
}

/// Stänger året som börjar `start` (krav L1 och S26).
#[server(prefix = "/api", endpoint = "close_rakenskapsar", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn close_rakenskapsar(id: String, start: String) -> Result<Change, ServerFnError> {
    server::close(id, start).await
}

/// Tar bort året som börjar `start` (krav Y10 och S26).
#[server(prefix = "/api", endpoint = "remove_rakenskapsar", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn remove_rakenskapsar(id: String, start: String) -> Result<Change, ServerFnError> {
    server::remove(id, start).await
}

/// Slutdatum för ett normalt år som börjar `start`, om `start` är den första dagen i en månad
/// (krav W68). Räknas i webbläsaren, utan tidszoner.
pub fn twelve_months_from(start: &str) -> Option<String> {
    let text = start.trim();
    let digits: String = match text.len() {
        10 if text.as_bytes()[4] == b'-' && text.as_bytes()[7] == b'-' => {
            text.chars().filter(|c| *c != '-').collect()
        }
        8 => text.to_owned(),
        _ => return None,
    };
    if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i32 = digits[0..4].parse().ok()?;
    let month: u32 = digits[4..6].parse().ok()?;
    let day: u32 = digits[6..8].parse().ok()?;
    if day != 1 || !(1..=12).contains(&month) {
        return None;
    }
    // Den tolfte månaden från och med startmånaden.
    let (year, month) = if month == 1 {
        (year, 12)
    } else {
        (year + 1, month - 1)
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    Some(format!("{year:04}-{month:02}-{last:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_months() {
        assert_eq!(
            twelve_months_from("2026-07-01").as_deref(),
            Some("2027-06-30")
        );
        assert_eq!(
            twelve_months_from("20260101").as_deref(),
            Some("2026-12-31")
        );
        assert_eq!(
            twelve_months_from("2027-03-01").as_deref(),
            Some("2028-02-29")
        );
        assert_eq!(
            twelve_months_from("2026-03-01").as_deref(),
            Some("2027-02-28")
        );
        assert_eq!(twelve_months_from("2026-07-15"), None);
        assert_eq!(twelve_months_from("2026-13-01"), None);
        assert_eq!(twelve_months_from("2026-07"), None);
    }
}
