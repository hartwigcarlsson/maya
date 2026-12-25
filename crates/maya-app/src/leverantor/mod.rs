//! Leverantörerna i webben: sidornas data, texterna med böjning, formulärets fält och server
//! functions (spec 007).

use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use crate::kontoplan::{BeslutStatus, tal};

#[cfg(feature = "ssr")]
mod server;
#[cfg(feature = "ssr")]
pub use server::{
    Besked, HandlingOutcome, NOTICE_COOKIE, Outcome, add_betalkonto, beslut, change, handla,
    notice_cookie, register, remove,
};

/// Fältet som säger vad en knapp på leverantörens sida gör, och betalkontot som den gäller.
pub const HANDLING_FIELD: &str = "handling";
pub const BETALKONTO_FIELD: &str = "betalkonto";
/// Id:t för förslaget som en knapp på listan gäller (krav S38).
pub const FORSLAG_FIELD: &str = "forslag";
/// Kryssrutan "Gör till förvalt" i "Lägg till betalkonto".
pub const FORVALT_FIELD: &str = "forvalt";
/// Id:t för leverantörens senaste händelse när formuläret öppnades (krav V19).
pub const HANDELSE_FIELD: &str = "handelse";

/// Texterna i formulärets fält, som användaren skrev dem. Fältens namn är också deras `id` på
/// sidan och nycklarna i ett POST. Ett fält som saknas räknas som tomt.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Falt {
    pub namn: String,
    /// Landskoden, till exempel `SE`.
    pub land: String,
    pub organisationsnummer: String,
    pub momsregistreringsnummer: String,
    pub betalningsvillkor: String,
    /// `bankgiro`, `plusgiro`, `bankkonto`, `iban` eller tomt.
    pub sort: String,
    pub clearingnummer: String,
    pub nummer: String,
    pub bic: String,
    pub epost: String,
    pub adress: String,
    pub postnummer: String,
    pub ort: String,
    /// Id:t för leverantörens senaste händelse när sidan öppnades, i "Ändra leverantör" (krav
    /// V19).
    pub handelse: String,
    /// `1` när "Gör till förvalt" är ikryssad i "Lägg till betalkonto" (krav W106).
    pub forvalt: String,
}

/// Felet i ett fält (krav W91).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaltFel {
    /// Fältets `id`.
    pub falt: String,
    /// Fältets namn i sammanfattningen (krav W98).
    pub namn: String,
    pub text: String,
    /// Leverantören som redan har organisationsnumret, som adressen i länken "Öppna leverantören".
    pub oppna: Option<String>,
}

/// Ett formulär som kom tillbaka med fel (krav S36). Felen står i fältens ordning på sidan.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedLeverantor {
    pub falt: Falt,
    pub fel: Vec<FaltFel>,
    /// Uppgifterna hade ändrats sedan sidan öppnades, och inget sparades (krav W93).
    pub samtidigt: Option<Samtidigt>,
    /// Det gick inte av ett annat skäl än fälten.
    pub failed: bool,
}

/// Texterna när uppgifterna har ändrats sedan sidan öppnades (krav W93).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Samtidigt {
    /// Rutan över formuläret.
    pub text: String,
    /// De märkta fältens `id` och texten under dem, i fältens ordning på sidan.
    pub markta: Vec<(String, String)>,
}

/// En knapp som skickades från leverantörens sida eller från "Ta bort leverantör".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedHandling {
    /// Det gick inte, och orsaken står i serverns logg.
    pub failed: bool,
}

/// Vad en knapp på leverantörens sida gör (krav W92 och W106).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handling {
    Inaktivera,
    Aktivera,
    GorForvalt,
    TaBort,
}

impl Handling {
    const ALLA: [Self; 4] = [
        Self::Inaktivera,
        Self::Aktivera,
        Self::GorForvalt,
        Self::TaBort,
    ];

    /// Värdet i fältet `handling`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inaktivera => "inaktivera",
            Self::Aktivera => "aktivera",
            Self::GorForvalt => "gor_forvalt",
            Self::TaBort => "ta_bort",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALLA
            .into_iter()
            .find(|handling| handling.as_str() == text)
    }
}

/// Vad användaren beslutar om ett förslag på listan (krav S38, W102 och W104).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beslut {
    Godkann,
    Avvisa,
    Angra,
}

impl Beslut {
    const ALLA: [Self; 3] = [Self::Godkann, Self::Avvisa, Self::Angra];

    /// Värdet i fältet `handling`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Godkann => "godkann",
            Self::Avvisa => "avvisa",
            Self::Angra => "angra",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALLA
            .into_iter()
            .find(|beslut| beslut.as_str() == text)
    }
}

/// Leverantörsnumret i adressen. `01` och `+1` är inte leverantör 1.
pub fn parse_nummer(text: &str) -> Option<i64> {
    text.parse()
        .ok()
        .filter(|nummer: &i64| nummer.to_string() == text)
}

/// Ett antal med bokstäver till tolv och sedan med siffror, först i en mening: "Två", "13".
pub fn raknord(n: usize) -> String {
    const ORD: [&str; 12] = [
        "En", "Två", "Tre", "Fyra", "Fem", "Sex", "Sju", "Åtta", "Nio", "Tio", "Elva", "Tolv",
    ];
    n.checked_sub(1)
        .and_then(|i| ORD.get(i))
        .map_or_else(|| tal(n), |ord| (*ord).to_owned())
}

fn leverantor_ord(n: usize) -> &'static str {
    if n == 1 {
        "leverantör"
    } else {
        "leverantörer"
    }
}

/// "inaktiv" eller "inaktiva" (krav W88).
pub fn inaktiva_ord(n: usize) -> &'static str {
    if n == 1 { "inaktiv" } else { "inaktiva" }
}

/// "1 leverantör" eller "12 leverantörer", med talet som `.m-num`.
#[component]
pub fn AntalLeverantorer(n: usize) -> impl IntoView {
    view! {
        <span class="m-num">{tal(n)}</span>
        {format!(" {}", leverantor_ord(n))}
    }
}

/// Filtret som query med `?`, utan tomma värden (krav S37). Samma på servern och i webbläsaren.
pub fn filter_query(sok: &str, inaktiva: bool) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    if !sok.is_empty() {
        query.append_pair("sok", sok);
    }
    if inaktiva {
        query.append_pair("inaktiva", "1");
    }
    let query = query.finish();
    if query.is_empty() {
        query
    } else {
        format!("?{query}")
    }
}

/// Kortet "Leverantörer" på företagets sida (krav W86).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeverantorerKort {
    /// Alla leverantörer, även inaktiva.
    pub antal: usize,
    pub inaktiva: usize,
    /// Förslagen som väntar på godkännande.
    pub forslag: usize,
}

/// Det förvalda betalkontot i kolumnen "Betalas till" (krav W87).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BetalasTill {
    /// "Bankgiro".
    pub sort: String,
    pub nummer: String,
    /// Antalet betalkonton utöver det förvalda.
    pub fler: usize,
}

/// En leverantör i listan (krav W87).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeverantorRad {
    pub nummer: i64,
    pub namn: String,
    /// Landets namn, för en leverantör utanför Sverige.
    pub land: Option<String>,
    pub organisationsnummer: Option<String>,
    pub betalas_till: Option<BetalasTill>,
    pub aktiv: bool,
    /// Ett förslag som väntar vill ändra leverantören.
    pub i_forslag: bool,
}

/// En rad i ett förslags tabell (krav W102).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForslagRad {
    /// "Betalningsvillkor" eller "Nytt betalkonto".
    pub uppgift: String,
    /// Värdet i dag i ett förslag som väntar, annars värdet före förslaget. `None` när det är tomt.
    pub fore: Option<String>,
    pub efter: String,
    /// "Blir förvalt" och BIC.
    pub note: Option<String>,
    /// Värdena är nummer.
    pub num: bool,
}

/// Leverantören som ett förslag gäller, och det som förslaget vill (krav W102).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForslagInnehall {
    /// Förslaget gäller en ny leverantör.
    pub ny: bool,
    /// Leverantörsnumret, som en ny leverantör får när förslaget godkänns.
    pub nummer: Option<i64>,
    /// Leverantörens namn nu, när den finns.
    pub namn: Option<String>,
    pub rader: Vec<ForslagRad>,
}

/// Ett förslag som väntar (krav W102 och W103).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeverantorForslag {
    pub id: i64,
    /// Programmets namn, eller "ett namnlöst program".
    pub program: String,
    /// När förslaget kom, i svensk tid.
    pub tid: String,
    /// "genom din tillgång" eller "genom <namn>s tillgång".
    pub genom: String,
    pub motivering: String,
    pub innehall: ForslagInnehall,
    /// Förslaget lägger till ett betalkonto eller byter det förvalda.
    pub andrar_betalning: bool,
    /// "Förslaget går inte att godkänna: <orsak>. …"
    pub hinder: Option<String>,
}

/// "Ångra" för ett godkänt förslag (krav G15 och W104).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AngraView {
    pub gar: bool,
    /// Varför det inte går, eller att leverantören tas bort.
    pub hint: Option<String>,
}

/// Ett förslag under "Beslutade förslag" (krav W104).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeslutatForslag {
    pub id: i64,
    pub program: String,
    /// När beslutet togs, eller när förslaget ångrades, i svensk tid.
    pub tid: String,
    /// Vem som beslutade eller ångrade.
    pub av: String,
    pub status: BeslutStatus,
    pub innehall: ForslagInnehall,
    /// Innehållet är raderat (krav G17).
    pub raderat: bool,
    /// `None` för ett förslag som inte är godkänt.
    pub angra: Option<AngraView>,
}

/// Beskedet efter ett beslut, som får fokus (krav W104).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForslagBesked {
    pub text: String,
    /// Förslaget som går att ångra direkt.
    pub angra: Option<i64>,
}

/// Texten när filtret inte visar några leverantörer (krav W88).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tomt {
    /// Alla är inaktiva, med länken "Visa inaktiva".
    AllaInaktiva { href: String },
    /// Sökningen träffar inget, med länken "Visa alla leverantörer".
    IngenTraff { href: String },
}

/// Listan över leverantörer (krav W87 och W88).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeverantorerView {
    pub id: String,
    /// Företagets namn.
    pub name: String,
    pub sok: String,
    pub inaktiva: bool,
    /// Alla leverantörer, även inaktiva.
    pub totalt: usize,
    /// Länken "Rensa sökningen", när sok är satt.
    pub rensa: Option<String>,
    pub leverantorer: Vec<LeverantorRad>,
    pub tomt: Option<Tomt>,
    /// Beskedet efter en borttagning, från cookien (krav W93 och W95).
    pub besked: Option<String>,
    /// Beskedet efter ett beslut om ett förslag, från cookien.
    pub forslag_besked: Option<ForslagBesked>,
    /// Förslagen som väntar, det äldsta först.
    pub forslag: Vec<LeverantorForslag>,
    /// De tio senast beslutade förslagen, det senaste först.
    pub beslutade: Vec<BeslutatForslag>,
}

/// Ett betalkonto på leverantörens sida (krav W106).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BetalkontoRad {
    pub id: i64,
    /// "Bankgiro".
    pub sort: String,
    pub nummer: String,
    pub bic: Option<String>,
    pub forvalt: bool,
    /// "bankgiro 991-2346", i knapparnas `aria-label`.
    pub beskrivning: String,
}

/// En händelse i leverantörens historik (krav W94).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistorikRad {
    /// I svensk tid, som `2026-12-25 10:14`.
    pub tid: String,
    /// En rad per ändrat fält.
    pub texter: Vec<String>,
    pub av: String,
    /// "från förslag av <program>".
    pub forslag: Option<String>,
}

/// Beskedet överst på leverantörens sida, från cookien.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BeskedView {
    Text(String),
    /// Leverantören är just registrerad (krav W90).
    Registrerad {
        /// En annan leverantör med samma namn (krav V20).
        samma_namn: Option<i64>,
    },
}

/// Leverantörens sida (krav W92). Det som inte är ifyllt är `None`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeverantorView {
    pub id: String,
    pub nummer: i64,
    pub namn: String,
    pub aktiv: bool,
    /// Dagen då leverantören registrerades, i svensk tid, och vem som gjorde det.
    pub registrerad: String,
    pub registrerad_av: String,
    pub land: String,
    pub organisationsnummer: Option<String>,
    pub momsregistreringsnummer: Option<String>,
    /// "30 dagar".
    pub betalningsvillkor: Option<String>,
    /// Det förvalda först.
    pub betalkonton: Vec<BetalkontoRad>,
    pub epost: Option<String>,
    /// Adressens rader, och sist postnumret och orten på samma rad.
    pub adress: Vec<String>,
    /// Den senaste händelsen först.
    pub historik: Vec<HistorikRad>,
    pub besked: Option<BeskedView>,
    /// Förslagen som väntar och vill ändra leverantören: id:t och programmets namn.
    pub forslag: Vec<(i64, String)>,
}

/// "Ändra leverantör" (krav W99).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditLeverantorView {
    pub id: String,
    pub nummer: i64,
    pub namn: String,
    /// Uppgifterna som de visas i webben, och händelsens id.
    pub falt: Falt,
    pub lander: Vec<(String, String)>,
}

/// "Lägg till betalkonto" (krav W106).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBetalkontoView {
    pub id: String,
    pub nummer: i64,
    pub namn: String,
    /// Leverantören har redan ett betalkonto, så ett till blir inte förvalt av sig självt.
    pub har_konton: bool,
}

/// "Ta bort <namn>?" (krav W95).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveLeverantorView {
    pub id: String,
    pub nummer: i64,
    pub namn: String,
}

/// "Registrera leverantör" (krav W89).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewLeverantorView {
    pub id: String,
    /// Landskoderna och namnen i svensk bokstavsordning (krav V5).
    pub lander: Vec<(String, String)>,
}

/// Listan med filtret i `query`, utan `?` (krav S37). `None` för ett företag som inte finns eller
/// inte är användarens (krav S35).
#[server(prefix = "/api", endpoint = "leverantorer_page", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn read_leverantorer_page(
    id: String,
    query: String,
) -> Result<Option<LeverantorerView>, ServerFnError> {
    server::leverantorer_page(id, query).await
}

/// "Registrera leverantör".
#[server(prefix = "/api", endpoint = "new_leverantor", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn new_leverantor(id: String) -> Result<Option<NewLeverantorView>, ServerFnError> {
    server::new_leverantor(id).await
}

/// Leverantörens sida. `None` för en leverantör som inte finns, som för företaget (krav S35).
#[server(prefix = "/api", endpoint = "leverantor_page", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn read_leverantor_page(
    id: String,
    nummer: i64,
) -> Result<Option<LeverantorView>, ServerFnError> {
    server::leverantor_page(id, nummer).await
}

/// "Ändra leverantör".
#[server(prefix = "/api", endpoint = "edit_leverantor", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn edit_leverantor(
    id: String,
    nummer: i64,
) -> Result<Option<EditLeverantorView>, ServerFnError> {
    server::edit_leverantor(id, nummer).await
}

/// "Lägg till betalkonto".
#[server(prefix = "/api", endpoint = "new_betalkonto", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn new_betalkonto(
    id: String,
    nummer: i64,
) -> Result<Option<NewBetalkontoView>, ServerFnError> {
    server::new_betalkonto(id, nummer).await
}

/// "Ta bort <namn>?". Själva borttagningen är ett POST (krav S36).
#[server(prefix = "/api", endpoint = "remove_leverantor", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn remove_leverantor(
    id: String,
    nummer: i64,
) -> Result<Option<RemoveLeverantorView>, ServerFnError> {
    server::remove_leverantor_page(id, nummer).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Krav W88 och W98: räkneorden och böjningen.
    #[test]
    fn texts() {
        assert_eq!(raknord(1), "En");
        assert_eq!(raknord(2), "Två");
        assert_eq!(raknord(12), "Tolv");
        assert_eq!(raknord(13), "13");
        assert_eq!(leverantor_ord(1), "leverantör");
        assert_eq!(leverantor_ord(0), "leverantörer");
        assert_eq!(inaktiva_ord(1), "inaktiv");
        assert_eq!(inaktiva_ord(2), "inaktiva");
    }

    /// Bara numret som det skrivs i adressen, och bara knapparnas egna värden.
    #[test]
    fn address_and_buttons() {
        assert_eq!(parse_nummer("12"), Some(12));
        for text in ["", "abc", "01", "+1", " 1", "1.0"] {
            assert_eq!(parse_nummer(text), None, "{text}");
        }
        for handling in Handling::ALLA {
            assert_eq!(Handling::parse(handling.as_str()), Some(handling));
        }
        assert_eq!(Handling::parse(""), None);
        for beslut in Beslut::ALLA {
            assert_eq!(Beslut::parse(beslut.as_str()), Some(beslut));
        }
        assert_eq!(Beslut::parse("ta_bort"), None);
    }

    /// Krav S37: tomma värden står inte i adressen.
    #[test]
    fn filter_in_address() {
        assert_eq!(filter_query("", false), "");
        assert_eq!(filter_query("", true), "?inaktiva=1");
        assert_eq!(
            filter_query("å & ö", true),
            "?sok=%C3%A5+%26+%C3%B6&inaktiva=1"
        );
    }
}
