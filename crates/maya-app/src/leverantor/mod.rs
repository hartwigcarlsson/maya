//! Leverantörerna i webben: sidornas data, texterna med böjning, formulärets fält och server
//! functions (spec 007).

use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use crate::kontoplan::tal;

#[cfg(feature = "ssr")]
mod server;
#[cfg(feature = "ssr")]
pub use server::{Besked, NOTICE_COOKIE, RegisterOutcome, notice_cookie, register};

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
    /// Det gick inte av ett annat skäl än fälten.
    pub failed: bool,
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
