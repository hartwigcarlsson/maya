//! Kontoplanen i webben: sidornas data, texterna med böjning, felen i formulären och server
//! functions (spec 006).

use leptos::prelude::*;
use serde::{Deserialize, Serialize};

#[cfg(feature = "ssr")]
mod server;
#[cfg(feature = "ssr")]
pub use server::{
    AddOutcome, ChangeOutcome, CreateOutcome, KontoFalt, NOTICE_COOKIE, add, cancel_location,
    change, create, notice_cookie,
};

/// Fältens namn i formulären, som också är nycklarna i ett POST utan JavaScript.
pub const NUMMER_FIELD: &str = "nummer";
pub const NAMN_FIELD: &str = "namn";
pub const AKTIV_FIELD: &str = "aktiv";
/// "Avbryt" är en knapp i formuläret, så att servern svarar med 303 (krav W75 och W76).
pub const AVBRYT_FIELD: &str = "avbryt";

/// Flikarna med värdet i queryn och texten (krav S33 och W73).
pub const FLIKAR: [(&str, &str); 8] = [
    ("", "Alla"),
    ("1", "1 Tillgångar"),
    ("2", "2 Eget kapital och skulder"),
    ("3", "3 Intäkter"),
    ("4", "4 Varor och material"),
    ("5-6", "5–6 Övriga externa kostnader"),
    ("7", "7 Personal och avskrivningar"),
    ("8", "8 Finansiella poster och resultat"),
];

/// Ett tal med hårt blanksteg mellan tusentalen, som `1 000` (krav W85).
pub fn tal(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(digit);
    }
    out
}

/// "1 konto" eller "130 konton".
pub fn konton(n: usize) -> String {
    format!("{} {}", tal(n), konto_ord(n))
}

fn konto_ord(n: usize) -> &'static str {
    if n == 1 { "konto" } else { "konton" }
}

/// Raden över tabellen: "Visar 130 konton" när alla syns, annars "Visar 12 av 130 konton"
/// (krav W73).
pub fn visar(visas: usize, totalt: usize) -> String {
    if visas == totalt {
        format!("Visar {}", konton(visas))
    } else {
        format!("Visar {} av {}", tal(visas), konton(totalt))
    }
}

/// "1 ändring är gjord" eller "2 ändringar är gjorda" (krav W80 och W85).
pub fn andringar_gjorda(n: usize) -> String {
    if n == 1 {
        format!("{} ändring är gjord", tal(n))
    } else {
        format!("{} ändringar är gjorda", tal(n))
    }
}

/// "2 förslag väntar på ditt godkännande" (krav W70, W77 och W85).
pub fn forslag_vantar(n: usize) -> String {
    format!("{} förslag väntar på ditt godkännande", tal(n))
}

/// Ett tal som `.m-num` (krav W85).
#[component]
pub fn Tal(n: usize) -> impl IntoView {
    view! { <span class="m-num">{tal(n)}</span> }
}

/// "1 konto" med talet som `.m-num`.
#[component]
pub fn Konton(n: usize) -> impl IntoView {
    view! {
        <Tal n />
        {format!(" {}", konto_ord(n))}
    }
}

/// Kontogruppen för det som står i fältet Kontonummer, när det är fyra siffror mellan 1000
/// och 8999 (krav J4 och W75). Räknas i webbläsaren, som i `maya-core`. `kontogrupper` är
/// sorterade på nummer.
pub fn kontogrupp_text(kontogrupper: &[(u8, String)], nummer: &str) -> Option<String> {
    let nummer = nummer.trim();
    if nummer.len() != 4 || !nummer.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let nummer: u16 = nummer.parse().ok()?;
    if !(1000..=8999).contains(&nummer) {
        return None;
    }
    let prefix = nummer / 100;
    kontogrupper
        .iter()
        .rev()
        .find(|(grupp, _)| u16::from(*grupp) <= prefix)
        .map(|(grupp, namn)| format!("Kontogrupp {grupp} {namn}"))
}

/// Fel under Kontonummer (krav W75).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NummerFel {
    Missing,
    Format,
    Exists { nummer: u16, namn: String },
    ExistsInactive { nummer: u16, namn: String },
}

impl NummerFel {
    pub fn text(&self) -> String {
        match self {
            Self::Missing => "Skriv kontonummer.".to_owned(),
            Self::Format => "Kontonumret ska vara fyra siffror mellan 1000 och 8999.".to_owned(),
            Self::Exists { nummer, namn } => format!("Konto {nummer} finns redan: {namn}."),
            Self::ExistsInactive { nummer, namn } => {
                format!("Konto {nummer} finns redan men är inaktivt: {namn}.")
            }
        }
    }
}

/// Fel under Namn (krav W75 och W76).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NamnFel {
    Missing,
    TooLong,
    Styrtecken,
}

impl NamnFel {
    pub fn text(self) -> &'static str {
        match self {
            Self::Missing => "Skriv kontots namn.",
            Self::TooLong => "Namnet får vara högst 200 tecken.",
            Self::Styrtecken => "Namnet får inte ha radbrytningar eller andra styrtecken.",
        }
    }
}

/// Felen i "Lägg till konto". Båda fälten kontrolleras på en gång.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NyttKontoFel {
    pub nummer: Option<NummerFel>,
    pub namn: Option<NamnFel>,
}

impl NyttKontoFel {
    /// Id för det första fältet med fel, som får fokus.
    pub fn first_field(&self) -> &'static str {
        if self.nummer.is_some() || self.namn.is_none() {
            NUMMER_FIELD
        } else {
            NAMN_FIELD
        }
    }
}

/// "Skapa kontoplan" som skickades utan JavaScript och inte gick (krav S30).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedKontoplan {
    pub failed: bool,
}

/// "Lägg till konto" som kom tillbaka med fel (krav S31).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedNyttKonto {
    pub nummer: String,
    pub namn: String,
    pub errors: NyttKontoFel,
    pub failed: bool,
}

/// Formuläret på kontots sida som kom tillbaka med fel (krav S31).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedKonto {
    pub namn: String,
    pub aktiv: bool,
    pub error: Option<NamnFel>,
    pub failed: bool,
}

/// Formuläret som servern fick, om sidan renderas som svar på ett POST. Servern lägger det i
/// Leptos context.
pub fn posted<T: Clone + Send + Sync + 'static>() -> Option<T> {
    #[cfg(feature = "ssr")]
    {
        use_context::<T>()
    }
    #[cfg(not(feature = "ssr"))]
    {
        None
    }
}

/// En flik i kontoplanen (krav W73).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlikView {
    pub label: String,
    pub count: usize,
    pub href: String,
    pub selected: bool,
}

/// Ett konto i tabellen (krav W74).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KontoRad {
    pub nummer: u16,
    pub namn: String,
    pub aktiv: bool,
    /// "Eget konto" eller "Hette <namn> i BAS 2026".
    pub note: Option<String>,
    /// Ett förslag som väntar ändrar kontot: "I ett förslag som väntar".
    pub i_forslag: bool,
}

/// En ändring i ett förslag (krav W77 och W78).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndringRad {
    /// "Lägg till", "Byt namn", "Inaktivera", "Aktivera" eller "Ta bort".
    pub typ: String,
    pub nummer: u16,
    /// Namnet i förslaget, eller kontots namn när ändringen inte har något namn.
    pub namn: String,
    /// "Kontogrupp 69 Övriga externa kostnader" eller "Heter i dag <namn>".
    pub note: Option<String>,
    /// "Går inte: <orsak>.", bara för ett förslag som väntar.
    pub hinder: Option<String>,
}

/// Ett förslag som väntar (krav W77).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForslagKort {
    pub id: i64,
    /// Programmets namn, eller "ett namnlöst program".
    pub program: String,
    /// När förslaget kom, i svensk tid.
    pub tid: String,
    pub antal: usize,
    /// "genom din tillgång" eller "genom <namn>s tillgång".
    pub genom: String,
    pub motivering: String,
    pub andringar: Vec<AndringRad>,
    /// "Förslaget går inte att godkänna: <orsak>. …", när en ändring inte går (krav G6).
    pub hinder: Option<String>,
}

/// Ett beslutat förslag har status godkänt, avvisat eller ångrat (krav W78).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BeslutStatus {
    Godkant,
    Avvisat,
    Angrat,
}

/// Ett förslag under "Beslutade förslag" (krav W78 och W79).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeslutatKort {
    pub id: i64,
    pub program: String,
    /// När beslutet togs, eller när förslaget ångrades, i svensk tid.
    pub tid: String,
    /// Vem som beslutade eller ångrade.
    pub av: String,
    pub status: BeslutStatus,
    pub andringar: Vec<AndringRad>,
    /// Ett godkänt förslag som går att ångra (krav G8).
    pub angrabart: bool,
}

/// Svaret på "Godkänn", "Avvisa" och "Ångra" (krav S32 och W80).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Beslutssvar {
    /// Beskedet, och för ett godkänt förslag som går att ångra dess id för "Ångra".
    Done { text: String, angra: Option<i64> },
    /// Förslaget eller kontona har ändrats sedan sidan hämtades, och inget har ändrats.
    Changed,
}

/// Vad användaren gör med ett förslag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Handling {
    Godkann,
    Avvisa,
    Angra,
}

impl Handling {
    /// Verbet i felen: "godkänna", "avvisa" och "ångra".
    pub fn verb(self) -> &'static str {
        match self {
            Self::Godkann => "godkänna",
            Self::Avvisa => "avvisa",
            Self::Angra => "ångra",
        }
    }

    /// Knappens text medan servern svarar (krav W80).
    pub fn busy(self) -> &'static str {
        match self {
            Self::Godkann => "Godkänner …",
            Self::Avvisa => "Avvisar …",
            Self::Angra => "Ångrar …",
        }
    }

    /// Servern avvisade för att något har ändrats (krav W80).
    pub fn changed(self) -> String {
        format!(
            "Förslaget gick inte att {}, eftersom kontoplanen har ändrats sedan sidan öppnades. Sidan är uppdaterad.",
            self.verb()
        )
    }

    /// Andra fel (krav W80).
    pub fn failed(self) -> String {
        format!("Förslaget gick inte att {}. Försök igen.", self.verb())
    }
}

/// "a", "a och b", "a, b och c".
pub fn lista(delar: &[String]) -> String {
    match delar {
        [] => String::new(),
        [ensam] => ensam.clone(),
        [forsta @ .., sista] => format!("{} och {sista}", forsta.join(", ")),
    }
}

/// "genom din tillgång" eller "genom <namn>s tillgång", där ett namn som slutar på s, x eller
/// z inte får något s (krav W77).
pub fn genom(egen: bool, namn: &str) -> String {
    if egen {
        "genom din tillgång".to_owned()
    } else if namn.ends_with(['s', 'x', 'z', 'S', 'X', 'Z']) {
        format!("genom {namn} tillgång")
    } else {
        format!("genom {namn}s tillgång")
    }
}

/// "1 ändring" eller "12 ändringar".
pub fn andringar_ord(n: usize) -> &'static str {
    if n == 1 { "ändring" } else { "ändringar" }
}

/// En kontogrupp med sina konton i tabellen, som `19 Kassa och bank`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GruppView {
    pub rubrik: String,
    pub konton: Vec<KontoRad>,
}

/// Texten när filtret inte visar några konton (krav W74).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tomt {
    /// Fliken har inga konton, utan sökning.
    Flik { text: String },
    /// Andra kontoklasser har träffar, med länken "Visa alla träffar".
    AndraKlasser {
        text: String,
        andra: String,
        href: String,
    },
    /// Inga träffar alls, med länken "Visa alla konton".
    Ingen { href: String },
}

/// Kontoplanens sida (krav W72–W74).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KontoplanView {
    pub id: String,
    /// Företagets namn.
    pub name: String,
    /// "BAS 2026, urval för aktiebolag · skapad 2026-12-23 av <namn>".
    pub skapad: String,
    pub flikar: Vec<FlikView>,
    /// Värdet för vald flik i queryn: tomt, `1`–`8` eller `5-6`.
    pub klass: String,
    pub sok: String,
    pub inaktiva: bool,
    pub visas: usize,
    pub totalt: usize,
    /// Länken "Rensa sökningen", när sok är satt.
    pub rensa: Option<String>,
    pub grupper: Vec<GruppView>,
    pub tomt: Option<Tomt>,
    /// Beskedet efter en ändring, från cookien.
    pub besked: Option<String>,
    /// Kontoplanen skapades just, och rubriken får fokus (krav W72).
    pub skapad_nu: bool,
    /// Förslagen som väntar, det äldsta först (krav W77).
    pub forslag: Vec<ForslagKort>,
    /// De tio senast beslutade förslagen, det senaste beslutet först (krav W78).
    pub beslutade: Vec<BeslutatKort>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KontoplanPage {
    View(Box<KontoplanView>),
    NoKontoplan { id: String },
    NotFound,
}

/// "Skapa kontoplan" (krav W71).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewKontoplanView {
    pub id: String,
    pub name: String,
    /// Urvalet: nummer, namn och kontogrupp, som `19 Kassa och bank`.
    pub konton: Vec<(u16, String, String)>,
    /// Beskedet om eget kapital för ett företag som inte är aktiebolag.
    pub eget_kapital: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewKontoplanPage {
    Form(NewKontoplanView),
    HasKontoplan { id: String },
    NotFound,
}

/// "Lägg till konto" (krav W75).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewKontoView {
    pub id: String,
    /// Alla kontogrupper, sorterade på nummer, för raden med gruppen.
    pub kontogrupper: Vec<(u8, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewKontoPage {
    Form(NewKontoView),
    NoKontoplan { id: String },
    NotFound,
}

/// En rad i kontots historik (krav W76).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistorikRad {
    /// I svensk tid, som `2026-12-23 13:00`.
    pub tid: String,
    pub text: String,
    pub av: String,
    /// "från förslag av <program>".
    pub forslag: Option<String>,
}

/// Kontots sida (krav W76).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KontoView {
    pub id: String,
    pub nummer: u16,
    pub namn: String,
    pub aktiv: bool,
    /// Som `69 Övriga externa kostnader`.
    pub kontogrupp: String,
    /// "Från BAS 2026", "Eget konto" eller "Från BAS 2026, hette <namn>".
    pub ursprung: String,
    pub fran_urvalet: bool,
    pub historik: Vec<HistorikRad>,
    /// Förslag som väntar och gäller kontot: förslagets id och beskedet (krav W76).
    pub forslag: Vec<(i64, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KontoPage {
    View(KontoView),
    NoKontoplan { id: String },
    NotFound,
}

/// Svaret på "Ta bort konto". `location` är kontoplanen som sidan går till, med beskedet i
/// cookien (krav W76 och J9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Borttagning {
    Done {
        location: String,
    },
    /// Kontot fanns inte längre. Servern svarar att något har ändrats (krav S32 och J9).
    Changed {
        location: String,
    },
}

/// Kontoplanens sida med filtret i `query`, utan `?` (krav S33). Ett företag som inte finns
/// eller inte är användarens ger `NotFound`.
#[server(prefix = "/api", endpoint = "kontoplan_page", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn read_kontoplan_page(
    id: String,
    query: String,
) -> Result<KontoplanPage, ServerFnError> {
    server::kontoplan_page(id, query).await
}

/// "Skapa kontoplan".
#[server(prefix = "/api", endpoint = "new_kontoplan", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn new_kontoplan(id: String) -> Result<NewKontoplanPage, ServerFnError> {
    server::new_kontoplan(id).await
}

/// "Lägg till konto".
#[server(prefix = "/api", endpoint = "new_konto", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn new_konto(id: String) -> Result<NewKontoPage, ServerFnError> {
    server::new_konto(id).await
}

/// Kontots sida.
#[server(prefix = "/api", endpoint = "konto_page", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn read_konto_page(id: String, nummer: u16) -> Result<KontoPage, ServerFnError> {
    server::konto_page(id, nummer).await
}

/// Tar bort kontot. Webbläsaren skickar bara företagets id och numret (krav S32).
#[server(prefix = "/api", endpoint = "remove_konto", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn remove_konto(id: String, nummer: u16) -> Result<Borttagning, ServerFnError> {
    server::remove(id, nummer).await
}

/// Godkänner förslaget. Webbläsaren skickar bara företagets id och förslagets id (krav S32).
#[server(prefix = "/api", endpoint = "approve_forslag", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn approve_forslag(id: String, forslag_id: i64) -> Result<Beslutssvar, ServerFnError> {
    server::beslut(id, forslag_id, Handling::Godkann).await
}

/// Avvisar förslaget (krav S32).
#[server(prefix = "/api", endpoint = "reject_forslag", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn reject_forslag(id: String, forslag_id: i64) -> Result<Beslutssvar, ServerFnError> {
    server::beslut(id, forslag_id, Handling::Avvisa).await
}

/// Ångrar ett godkänt förslag (krav S32 och G8).
#[server(prefix = "/api", endpoint = "undo_forslag", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn undo_forslag(id: String, forslag_id: i64) -> Result<Beslutssvar, ServerFnError> {
    server::beslut(id, forslag_id, Handling::Angra).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Krav W85: tal över 999 med hårt blanksteg och `.m-num`, och ental böjda.
    #[test]
    fn texts() {
        assert_eq!(tal(1), "1");
        assert_eq!(tal(999), "999");
        assert_eq!(tal(1000), "1\u{a0}000");
        assert_eq!(tal(1_234_567), "1\u{a0}234\u{a0}567");
        assert_eq!(konton(1), "1 konto");
        assert_eq!(konton(130), "130 konton");
        assert_eq!(konton(1000), "1\u{a0}000 konton");
        assert_eq!(visar(1, 1), "Visar 1 konto");
        assert_eq!(visar(130, 130), "Visar 130 konton");
        assert_eq!(visar(1, 130), "Visar 1 av 130 konton");
        assert_eq!(visar(1000, 1000), "Visar 1\u{a0}000 konton");
        assert_eq!(andringar_gjorda(1), "1 ändring är gjord");
        assert_eq!(andringar_gjorda(2), "2 ändringar är gjorda");
        assert_eq!(forslag_vantar(1), "1 förslag väntar på ditt godkännande");
        assert_eq!(forslag_vantar(2), "2 förslag väntar på ditt godkännande");
        assert_eq!(genom(true, "Anna Andersson"), "genom din tillgång");
        assert_eq!(
            genom(false, "Anna Andersson"),
            "genom Anna Anderssons tillgång"
        );
        assert_eq!(genom(false, "Klas"), "genom Klas tillgång");
        assert_eq!(genom(false, "Max"), "genom Max tillgång");
        assert_eq!(
            Handling::Godkann.changed(),
            "Förslaget gick inte att godkänna, eftersom kontoplanen har ändrats sedan sidan öppnades. Sidan är uppdaterad."
        );
        assert_eq!(
            Handling::Angra.failed(),
            "Förslaget gick inte att ångra. Försök igen."
        );
    }

    /// Krav W85: talet står i `.m-num`. Att rendera HTML kräver feature `ssr`.
    #[cfg(feature = "ssr")]
    #[test]
    fn texts_as_html() {
        use leptos::prelude::*;

        // Det hårda blanksteget står som tecknet U+00A0, som är samma sak som `&nbsp;`.
        assert_eq!(
            view! { <Tal n=1000 /> }.to_html(),
            "<span class=\"m-num\">1\u{a0}000</span>"
        );
        assert_eq!(
            view! { <Tal n=12 /> }.to_html(),
            "<span class=\"m-num\">12</span>"
        );
    }
}
