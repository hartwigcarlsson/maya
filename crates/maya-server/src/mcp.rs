//! MCP-endpointen. Översätter mellan MCP och kärnan och innehåller ingen egen logik.

use std::{borrow::Cow, collections::BTreeMap, net::SocketAddr, sync::Arc};

use axum::http::request::Parts;
use maya_core::{
    Database,
    auth::{Clock, Url},
    forslag::{
        self, AndringFel, AndringTyp, Avsandare, Forslag, ForslagFel, Hinder, NyAndring,
        NyttForslag, Ogiltigt,
    },
    kontoplan::{self, Filter, Klass, Kontoplan, Kontoplanen, NamnError},
    leverantor::{
        self, Betalkonto, BetalkontoInput, Leverantor, Leverantorer, OrganisationsnummerProblem,
        Sort, Uppgift,
        forslag::{self as leverantorforslag, KontoFel, MotiveringFel, NyKontoandring},
        land,
    },
    oauth::{Access, OAuth, SCOPE_PROPOSE, has_scope},
    organisation::{Organisation, OrganisationId, Organisations},
    rakenskapsar::{self, Rakenskapsar},
    system_status,
};
use rmcp::{
    Json, ServerHandler,
    handler::server::{router::tool::ToolRouter, tool::Extension, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned, de::Error as _};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use tracing::{error, info};

/// Värdar och origins som `/mcp` godtar (krav M3 i spec 001 och M10).
pub struct OwnAddresses {
    pub hosts: Vec<String>,
    pub origins: Vec<String>,
}

impl OwnAddresses {
    /// Den egna datorn med porten servern lyssnar på, och den offentliga adressen, så att
    /// `/mcp` fungerar bakom en proxy med HTTPS.
    pub fn new(address: SocketAddr, public_url: &Url) -> Self {
        let mut hosts = own_hosts(address);
        let mut origins: Vec<String> = hosts
            .iter()
            .map(|host| format!("http://{host}:{}", address.port()))
            .collect();
        if let (Some(host), Some(port)) =
            (public_url.host_str(), public_url.port_or_known_default())
        {
            let host = host.to_ascii_lowercase();
            // Med porten utskriven, så att rmcp jämför den.
            let origin = format!("{}://{host}:{port}", public_url.scheme());
            if !origins.contains(&origin) {
                origins.push(origin);
            }
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
        Self { hosts, origins }
    }
}

/// Tjänsten för `/mcp` och dess sessioner. `public_url` ger adressen i svaren. Sessionerna
/// stängs när `shutdown` avbryts.
pub fn service(
    db: Database,
    oauth: OAuth,
    own: &OwnAddresses,
    public_url: &Url,
    shutdown: &CancellationToken,
) -> (
    StreamableHttpService<MayaMcp, LocalSessionManager>,
    Arc<LocalSessionManager>,
) {
    // Hindrar en webbsida i användarens webbläsare från att anropa servern, direkt eller genom
    // DNS rebinding. `bearer` gör samma kontroll före token, och den här står kvar som en andra.
    let config = StreamableHttpServerConfig::default()
        .with_allowed_origins(own.origins.clone())
        .with_allowed_hosts(own.hosts.clone())
        .with_cancellation_token(shutdown.child_token());
    let sessions = Arc::new(LocalSessionManager::default());
    let issuer = public_url.as_str().trim_end_matches('/').to_owned();
    let service = StreamableHttpService::new(
        move || Ok(MayaMcp::new(db.clone(), oauth.clone(), issuer.clone())),
        sessions.clone(),
        config,
    );
    (service, sessions)
}

/// Namnen som servern nås på. Lyssnar den på alla adresser godtas bara den egna datorn.
fn own_hosts(address: SocketAddr) -> Vec<String> {
    let ip = address.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        ["127.0.0.1", "[::1]", "localhost"]
            .map(str::to_owned)
            .to_vec()
    } else if ip.is_ipv6() {
        vec![format!("[{ip}]")]
    } else {
        vec![ip.to_string()]
    }
}

#[derive(Clone)]
pub struct MayaMcp {
    db: Database,
    /// Programmets namn för förslagen (krav M25 i spec 006).
    oauth: OAuth,
    /// Dagens datum för räkenskapsåren och tiden för förslagen, samma klocka som webben.
    clock: Clock,
    /// Den offentliga adressen utan avslutande snedstreck, för länkar i svaren.
    issuer: String,
    tool_router: ToolRouter<Self>,
}

/// Användaren och godkännandet som `bearer` lade i anropet (krav M11). Ett tool tar aldrig
/// emot dem som argument.
fn access(parts: &Parts, tool: &str) -> Result<Access, String> {
    let access = parts.extensions.get::<Access>().cloned().ok_or_else(|| {
        error!("anropet av {tool} saknar token");
        "Anropet saknar inloggning.".to_owned()
    })?;
    // Krav M14.
    info!(tool = %tool, user_id = access.user.0, grant_id = access.grant.0, "MCP-anrop");
    Ok(access)
}

/// `bearer` svarar redan 403 när tillgången saknar propose (krav M24 i spec 006 och M36 i spec
/// 007). Kontrollen här gäller ett anrop som `bearer` läste på ett annat sätt än rmcp, till exempel
/// med name två gånger.
fn require_propose(access: &Access, tool: &str) -> Result<(), String> {
    if has_scope(&access.scope, SCOPE_PROPOSE) {
        return Ok(());
    }
    info!(tool = %tool, user_id = access.user.0, grant_id = access.grant.0, "anrop utan propose");
    Err("Tillgången saknar scope propose och får bara läsa. Användaren behöver logga in på nytt och godkänna att programmet får föreslå ändringar.".to_owned())
}

const SAVE_ERROR: &str = "Förslaget gick inte att spara. Orsaken står i Mayas logg.";

/// Texten när företaget har så många förslag som får vänta (krav M23 i spec 006).
fn too_many() -> String {
    format!(
        "Företaget har redan {} förslag som väntar. Användaren behöver godkänna eller avvisa dem först.",
        forslag::VANTAR_MAX
    )
}

/// Samma svar för ett okänt id, ett som inte är ett NanoID och en annan användares företag
/// (krav M17 i spec 005).
const NOT_FOUND: &str = "Företaget finns inte i Maya, eller så har du inte tillgång till det.";

/// Det största antalet konton i ett svar från list_konton utan klass och sok (risk R5). Med
/// 180 konton är svaret omkring 9 700 tokens, räknat som tecken delat med 3 på text och
/// structured content, och Claude Code varnar över 10 000 (testet `list_konton_size`).
const KONTON_MAX: usize = 180;

/// Användarens företag (krav M13).
#[derive(Serialize, JsonSchema)]
struct OrganisationsOutput {
    organisations: Vec<OrganisationOutput>,
}

#[derive(Serialize, JsonSchema)]
struct OrganisationOutput {
    /// Företagets id i Maya
    id: String,
    /// Organisationsnummer som 556677-8899
    organisationsnummer: String,
    /// Företagets namn
    name: String,
    /// När företaget registrerades i Maya, i UTC enligt RFC 3339
    registered_at: String,
}

impl From<&Organisation> for OrganisationOutput {
    fn from(organisation: &Organisation) -> Self {
        Self {
            id: organisation.id.to_string(),
            organisationsnummer: organisation.organisationsnummer.to_string(),
            name: organisation.name.clone(),
            registered_at: organisation.registered_at.to_string(),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct RakenskapsarInput {
    /// Företagets id i Maya, från list_organisations
    organisation_id: String,
}

/// Företagets form och räkenskapsår (krav M16).
#[derive(Serialize, JsonSchema)]
struct RakenskapsarOutput {
    /// Företagsformen, till exempel Aktiebolag, eller null om den inte är angiven
    foretagsform: Option<String>,
    /// Om räkenskapsåret måste vara kalenderår
    kalenderar: bool,
    /// Räkenskapsåren, det senaste först
    rakenskapsar: Vec<RakenskapsarOutputYear>,
}

#[derive(Serialize, JsonSchema)]
struct RakenskapsarOutputYear {
    /// Första dagen, som 2026-01-01
    start: String,
    /// Sista dagen, som 2026-12-31
    slut: String,
    /// öppet eller stängt
    status: &'static str,
    /// Om året är företagets första räkenskapsår
    forsta: bool,
    /// När året stängdes, i UTC enligt RFC 3339
    stangt_at: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct KontonInput {
    /// Företagets id i Maya, från list_organisations
    organisation_id: String,
    /// Kontoklass 1–8, till exempel 1 för tillgångar eller 3 för intäkter. Utan klass kommer alla kontoklasser
    #[schemars(range(min = 1, max = 8))]
    klass: Option<u8>,
    /// Kontonummer från början, som 19, eller en del av namnet, utan hänsyn till skiftläge
    sok: Option<String>,
    /// Ta med inaktiva konton, standard falskt
    inaktiva: Option<bool>,
}

/// Företagets kontoplan (krav M20 i spec 006).
#[derive(Serialize, JsonSchema)]
struct KontonOutput {
    /// Kontoplanen, eller null om företaget inte har någon än
    kontoplan: Option<KontoplanOutput>,
    /// Alla kontogrupper, sorterade på nummer
    kontogrupper: Vec<KontogruppOutput>,
    /// Kontona som klass, sok och inaktiva visar, sorterade på nummer
    konton: Vec<KontoOutput>,
    /// Antalet förslag som väntar på användarens godkännande
    forslag_som_vantar: usize,
}

#[derive(Serialize, JsonSchema)]
struct KontoplanOutput {
    /// Källan, till exempel "Mayas kontoplan för aktiebolag, version 1, BAS 2026 v 1.1"
    kalla: String,
    /// Alla konton i kontoplanen, även inaktiva
    antal_konton: usize,
    /// De inaktiva kontona bland dem
    inaktiva: usize,
}

#[derive(Serialize, JsonSchema)]
struct KontogruppOutput {
    /// Kontogruppens nummer, två siffror som 19
    nummer: u8,
    /// Kontogruppens namn
    namn: String,
}

#[derive(Serialize, JsonSchema)]
struct KontoOutput {
    /// Kontonummer, fyra siffror
    nummer: u16,
    /// Kontots namn
    namn: String,
    /// Om kontot är aktivt
    aktiv: bool,
    /// Kontogruppens nummer
    kontogrupp: u8,
    /// Om kontot är eget, alltså inte från urvalet ur BAS
    eget: bool,
}

impl KontonOutput {
    fn new(kontoplanen: &Kontoplanen, forslag_som_vantar: usize) -> Self {
        Self {
            kontoplan: Some(KontoplanOutput {
                kalla: kontoplanen.kalla.clone(),
                antal_konton: kontoplanen.totalt,
                inaktiva: kontoplanen.inaktiva,
            }),
            kontogrupper: kontoplanen
                .kontogrupper
                .iter()
                .map(|grupp| KontogruppOutput {
                    nummer: grupp.nummer,
                    namn: grupp.namn.clone(),
                })
                .collect(),
            konton: kontoplanen
                .konton
                .iter()
                .map(|konto| KontoOutput {
                    nummer: konto.nummer,
                    namn: konto.namn.clone(),
                    aktiv: konto.aktiv,
                    kontogrupp: konto.kontogrupp,
                    eget: !konto.fran_urvalet,
                })
                .collect(),
            forslag_som_vantar,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct ForslagInput {
    /// Företagets id i Maya, från list_organisations
    organisation_id: String,
    /// Varför ändringarna behövs, 1–2000 tecken. Användaren läser den innan förslaget godkänns
    motivering: String,
    /// Ändringarna, 1–100 stycken, med ett kontonummer högst en gång
    andringar: Vec<AndringInput>,
}

#[derive(Deserialize, JsonSchema)]
struct AndringInput {
    /// lagg_till, byt_namn, inaktivera, aktivera eller ta_bort
    typ: AndringTypInput,
    /// Kontonummer, fyra siffror mellan 1000 och 8999
    nummer: i64,
    /// Kontots namn på svenska, för lagg_till och byt_namn. Används inte för de andra typerna
    namn: Option<String>,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AndringTypInput {
    LaggTill,
    BytNamn,
    Inaktivera,
    Aktivera,
    TaBort,
}

impl From<AndringTypInput> for AndringTyp {
    fn from(typ: AndringTypInput) -> Self {
        match typ {
            AndringTypInput::LaggTill => Self::LaggTill,
            AndringTypInput::BytNamn => Self::BytNamn,
            AndringTypInput::Inaktivera => Self::Inaktivera,
            AndringTypInput::Aktivera => Self::Aktivera,
            AndringTypInput::TaBort => Self::TaBort,
        }
    }
}

/// Ett sparat förslag (krav M22 i spec 006).
#[derive(Serialize, JsonSchema)]
struct ForslagOutput {
    /// Förslagets id i företaget
    id: i64,
    /// vantar, eftersom förslaget just har sparats
    status: &'static str,
    /// Adressen där användaren godkänner eller avvisar förslaget
    url: String,
}

/// Argument som inte upprepas i felet när de inte följer schemat. serde skriver annars ut värdet,
/// som kan vara ett personnummer (krav M35 i spec 007).
struct UtanEko<T>(T);

impl<'de, T: DeserializeOwned> Deserialize<'de> for UtanEko<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde_json::from_value(Value::deserialize(deserializer)?)
            .map(Self)
            .map_err(|error| D::Error::custom(utan_varde(&error.to_string())))
    }
}

/// Felet från serde utan värdet: bara vilket fält som saknas, eller vad som väntades.
fn utan_varde(error: &str) -> String {
    if error.starts_with("missing field ") {
        return error.to_owned();
    }
    match error.rsplit_once(", expected ") {
        Some((_, expected)) => format!("invalid value, expected {expected}"),
        None => "invalid value".to_owned(),
    }
}

impl<T: JsonSchema> JsonSchema for UtanEko<T> {
    fn inline_schema() -> bool {
        T::inline_schema()
    }

    fn schema_name() -> Cow<'static, str> {
        T::schema_name()
    }

    fn schema_id() -> Cow<'static, str> {
        T::schema_id()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        T::json_schema(generator)
    }
}

/// Det största antalet leverantörer i ett svar från list_leverantorer (krav M30 i spec 007).
const LEVERANTORER_MAX: usize = 50;

/// Det största antalet betalkonton per leverantör i ett svar med flera leverantörer (krav M30 och
/// risk R5). Med 50 leverantörer med alla fält är svaret omkring 9 900 tokens med två betalkonton och
/// 11 300 med tre, räknat som [`KONTON_MAX`] (testet `list_leverantorer_size`).
const BETALKONTON_MAX: usize = 2;

#[derive(Deserialize, JsonSchema)]
struct LeverantorerInput {
    /// Företagets id i Maya, från list_organisations
    organisation_id: String,
    /// En del av namnet, leverantörsnumret, eller början av ett organisationsnummer, momsregistreringsnummer eller betalkonto, med eller utan bindestreck och blanksteg
    sok: Option<String>,
    /// Ta med inaktiva leverantörer, standard falskt
    inaktiva: Option<bool>,
}

/// Företagets leverantörer (krav M28 i spec 007).
#[derive(Serialize, JsonSchema)]
struct LeverantorerOutput {
    /// Leverantörerna som sok och inaktiva visar, sorterade på namn, högst 50
    leverantorer: Vec<LeverantorOutput>,
    /// Alla företagets leverantörer, även inaktiva
    antal_leverantorer: usize,
    /// De inaktiva bland dem
    antal_inaktiva: usize,
    /// Leverantörerna som sok och inaktiva ger, även de som inte ryms i svaret
    antal_traffar: usize,
    /// Antalet förslag om leverantörer som väntar på användarens godkännande
    forslag_som_vantar: usize,
}

#[derive(Serialize, JsonSchema)]
struct LeverantorOutput {
    /// Leverantörsnumret i Maya
    nummer: i64,
    /// Leverantörens namn
    namn: String,
    /// Landskod med två bokstäver, som SE
    land: String,
    /// Organisationsnummer utan skiljetecken, eller null om det saknas eller är ett personnummer
    organisationsnummer: Option<String>,
    /// Momsregistreringsnummer, eller null om det saknas eller innehåller ett personnummer
    momsregistreringsnummer: Option<String>,
    /// Om organisationsnumret eller momsregistreringsnumret finns men är ett personnummer, som inte lämnas ut
    personnummer: bool,
    /// Betalkontona, det förvalda först
    betalkonton: Vec<BetalkontoOutput>,
    /// Antalet betalkonton som inte ryms i svaret. Alla visas när sok ger en enda leverantör
    fler_betalkonton: usize,
    /// Betalningsvillkor i dagar
    betalningsvillkor: Option<u16>,
    /// Om leverantören är aktiv
    aktiv: bool,
}

/// Ett betalkonto har bara de fält som gäller det, så att svaret ryms (risk R5).
#[derive(Serialize, JsonSchema)]
struct BetalkontoOutput {
    /// Betalkontots id, för propose_leverantor
    id: i64,
    /// bankgiro, plusgiro, bankkonto eller iban
    sort: &'static str,
    /// Numret utan skiljetecken, eller null om det är ett personnummer
    nummer: Option<String>,
    /// Clearingnummer, bara för bankkonto
    #[serde(skip_serializing_if = "Option::is_none")]
    clearingnummer: Option<String>,
    /// BIC, bara för iban och när det är ifyllt
    #[serde(skip_serializing_if = "Option::is_none")]
    bic: Option<String>,
    /// Om betalkontot är förvalt
    forvalt: bool,
    /// Finns, och är sant, bara när numret är ett personnummer, som inte lämnas ut
    #[serde(skip_serializing_if = "Option::is_none")]
    personnummer: Option<bool>,
}

impl LeverantorOutput {
    /// Leverantören med högst `max` betalkonton och utan personnummer (krav M29).
    fn new(leverantor: &Leverantor, max: usize) -> Self {
        let nummer = |uppgift| {
            leverantor
                .sparat(uppgift)
                .filter(|_| !leverantor.is_personnummer(uppgift))
        };
        Self {
            nummer: leverantor.nummer,
            namn: leverantor.namn.clone(),
            land: leverantor.land.clone(),
            organisationsnummer: nummer(Uppgift::Organisationsnummer),
            momsregistreringsnummer: nummer(Uppgift::Momsregistreringsnummer),
            personnummer: leverantor.is_personnummer(Uppgift::Organisationsnummer)
                || leverantor.is_personnummer(Uppgift::Momsregistreringsnummer),
            betalkonton: leverantor
                .betalkonton
                .iter()
                .take(max)
                .map(BetalkontoOutput::from)
                .collect(),
            fler_betalkonton: leverantor.betalkonton.len().saturating_sub(max),
            betalningsvillkor: leverantor.betalningsvillkor,
            aktiv: leverantor.aktiv,
        }
    }
}

impl From<&Betalkonto> for BetalkontoOutput {
    fn from(konto: &Betalkonto) -> Self {
        let personnummer = konto.is_personnummer();
        Self {
            id: konto.id,
            sort: konto.sort.as_str(),
            nummer: (!personnummer).then(|| konto.nummer.clone()),
            clearingnummer: konto.clearingnummer.clone(),
            bic: konto.bic.clone(),
            forvalt: konto.forvalt,
            personnummer: personnummer.then_some(true),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct LeverantorForslagInput {
    /// Företagets id i Maya, från list_organisations
    organisation_id: String,
    /// Var uppgifterna kommer från och varför de behövs, på svenska, 1–2000 tecken. Användaren läser den innan förslaget godkänns
    motivering: String,
    /// Leverantörsnumret från list_leverantorer, för en ändring. Utan nummer föreslås en ny leverantör, och då krävs namn och land
    nummer: Option<i64>,
    /// Leverantörens namn, högst 200 tecken
    namn: Option<String>,
    /// Landskod med två bokstäver, som SE
    land: Option<String>,
    /// Organisationsnummer som på fakturan. För en enskild firma i Sverige är det personnumret
    organisationsnummer: Option<String>,
    /// Momsregistreringsnummer med landskoden först, som SE556677889901
    momsregistreringsnummer: Option<String>,
    /// Gatuadress eller box, med radbrytningar om det behövs, högst 200 tecken
    adress: Option<String>,
    /// Postnummer
    postnummer: Option<String>,
    /// Ort
    ort: Option<String>,
    /// E-postadress
    epost: Option<String>,
    /// Betalningsvillkor i dagar som text, 0–365, till exempel "30"
    #[serde(default, deserialize_with = "text_eller_heltal")]
    #[schemars(with = "Option<String>")]
    betalningsvillkor: Option<String>,
    /// Ändringar av betalkontona
    betalkonton: Option<Vec<KontoandringInput>>,
}

#[derive(Deserialize, JsonSchema)]
struct KontoandringInput {
    /// lagg_till, ta_bort eller gor_forvalt
    typ: KontoandringTyp,
    /// Betalkontots id från list_leverantorer, för ta_bort och gor_forvalt
    id: Option<i64>,
    /// För lagg_till: bankgiro, plusgiro, bankkonto eller iban
    sort: Option<String>,
    /// För lagg_till: numret som på fakturan. För bankkonto utan clearingnumret
    nummer: Option<String>,
    /// För lagg_till av bankkonto: clearingnumret, fyra siffror eller fem om det börjar på 8
    clearingnummer: Option<String>,
    /// För lagg_till av iban: BIC, om det står på fakturan
    bic: Option<String>,
    /// För lagg_till: gör det nya betalkontot till förvalt, standard falskt. Det första betalkontot blir alltid förvalt
    forvalt: Option<bool>,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum KontoandringTyp {
    LaggTill,
    TaBort,
    GorForvalt,
}

impl From<KontoandringInput> for NyKontoandring {
    fn from(andring: KontoandringInput) -> Self {
        // Inget betalkonto har id 0, så ett id som saknas ger samma fel som ett som inte finns.
        let id = andring.id.unwrap_or(0);
        match andring.typ {
            KontoandringTyp::LaggTill => Self::LaggTill {
                konto: BetalkontoInput {
                    sort: andring.sort.as_deref().and_then(Sort::parse),
                    nummer: andring.nummer.unwrap_or_default(),
                    clearingnummer: andring.clearingnummer.unwrap_or_default(),
                    bic: andring.bic.unwrap_or_default(),
                },
                forvalt: andring.forvalt.unwrap_or(false),
            },
            KontoandringTyp::TaBort => Self::TaBort(id),
            KontoandringTyp::GorForvalt => Self::GorForvalt(id),
        }
    }
}

/// Betalningsvillkoret är text i schemat, så att en tom sträng kan tömma det, men ett heltal godtas
/// också (krav M32 i spec 007).
fn text_eller_heltal<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(Value::Number(tal)) if !tal.is_f64() => Ok(Some(tal.to_string())),
        Some(_) => Err(D::Error::custom(
            "betalningsvillkor, expected a string such as \"30\"",
        )),
    }
}

/// Vilket program och vilken databas som körs.
#[derive(Serialize, JsonSchema)]
struct SystemStatusOutput {
    /// Mayas programversion
    version: &'static str,
    /// Nummer på den senaste migrationen i databasen
    schema_version: i64,
    /// Databasens id, satt när den skapades
    instance_id: String,
    /// När databasen skapades, i UTC enligt RFC 3339
    created_at: String,
}

// Varje anrop har en token med scope read, kontrollerad i `bearer` (krav M7 och M12).
// propose_kontoandringar och propose_leverantor kräver också propose (krav M24 i spec 006 och M36 i
// spec 007). Inget tool ändrar kontoplanen eller leverantörerna: ett förslag ändrar något först när
// användaren har beslutat om det i webben.
#[tool_router(router = tool_router)]
impl MayaMcp {
    fn new(db: Database, oauth: OAuth, issuer: String) -> Self {
        let mut tool_router = Self::tool_router();
        // Beskrivningarna har serverns offentliga adress (krav M15 och M21).
        for route in tool_router.map.values_mut() {
            if let Some(description) = &route.attr.description {
                route.attr.description = Some(description.replace("<issuer>", &issuer).into());
            }
        }
        Self {
            db,
            clock: oauth.auth().clock().clone(),
            oauth,
            issuer,
            tool_router,
        }
    }

    /// Visar användarens företag i Maya: id, organisationsnummer, namn och när företaget registrerades. Id:t används med list_rakenskapsar, list_konton, propose_kontoandringar, list_leverantorer och propose_leverantor.
    #[tool(
        name = "list_organisations",
        title = "Företag",
        annotations(title = "Företag", read_only_hint = true, open_world_hint = false),
        output_schema = rmcp::handler::server::tool::schema_for_output::<OrganisationsOutput>()
    )]
    async fn list_organisations(
        &self,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, String> {
        let access = access(&parts, "list_organisations")?;
        let organisations = Organisations::new(&self.db)
            .list(access.user)
            .await
            .map_err(|read_error| {
                // Orsaken hör hemma i loggen, inte hos klienten.
                error!("{read_error}");
                "Företagen gick inte att läsa. Orsaken står i Mayas logg.".to_owned()
            })?;
        // Som webben: organisationsnummer med bindestreck och dagen i svensk tid.
        let text = if organisations.is_empty() {
            format!(
                "Du har inga företag i Maya än. Registrera ett på {}/foretag.",
                self.issuer
            )
        } else {
            organisations
                .iter()
                .map(|organisation| {
                    format!(
                        "{} ({}), registrerat {}, id {}",
                        organisation.name,
                        organisation.organisationsnummer,
                        maya_app::time::to_day(organisation.registered_at),
                        organisation.id
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let output = OrganisationsOutput {
            organisations: organisations.iter().map(OrganisationOutput::from).collect(),
        };
        let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
        result.structured_content = Some(json!(output));
        Ok(result)
    }

    /// Visar ett av användarens företags företagsform och räkenskapsår, med start, slut och om året är öppet eller stängt. Räkenskapsår läggs till, stängs och tas bort i webben på <issuer>/foretag/<id>, inte genom tools. organisation_id är id:t från list_organisations.
    #[tool(
        name = "list_rakenskapsar",
        title = "Räkenskapsår",
        annotations(title = "Räkenskapsår", read_only_hint = true, open_world_hint = false),
        output_schema = rmcp::handler::server::tool::schema_for_output::<RakenskapsarOutput>()
    )]
    async fn list_rakenskapsar(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<RakenskapsarInput>,
    ) -> Result<CallToolResult, String> {
        let access = access(&parts, "list_rakenskapsar")?;
        let id = OrganisationId::parse(&input.organisation_id).ok_or(NOT_FOUND)?;
        let oversikt = match Rakenskapsar::new(&self.db, self.clock.clone())
            .oversikt(access.user, &id)
            .await
        {
            Ok(oversikt) => oversikt,
            Err(rakenskapsar::Error::NotFound) => return Err(NOT_FOUND.to_owned()),
            Err(read_error) => {
                // Orsaken hör hemma i loggen, inte hos klienten.
                error!(organisation_id = %id, "{read_error}");
                return Err(
                    "Räkenskapsåren gick inte att läsa. Orsaken står i Mayas logg.".to_owned(),
                );
            }
        };
        let text = match oversikt.describe() {
            None => format!(
                "Företaget har inget räkenskapsår i Maya än. Lägg till det på {}/foretag/{id}.",
                self.issuer
            ),
            Some(describe) => {
                let form = oversikt
                    .foretagsform
                    .map_or("Företagsform inte angiven", |foretagsform| {
                        foretagsform.form.label()
                    });
                let mut lines = vec![format!("{form}, räkenskapsår {describe}")];
                for ar in &oversikt.ar {
                    let mut line = match &ar.stangt {
                        None => format!("{}, öppet", ar.period),
                        Some(stangt) => format!(
                            "{}, stängt {}",
                            ar.period,
                            maya_app::time::to_day(stangt.at)
                        ),
                    };
                    if ar.forsta {
                        line.push_str(", företagets första räkenskapsår");
                    }
                    lines.push(line);
                }
                lines.join("\n")
            }
        };
        let output = RakenskapsarOutput {
            foretagsform: oversikt
                .foretagsform
                .map(|foretagsform| foretagsform.form.label().to_owned()),
            kalenderar: oversikt
                .foretagsform
                .is_some_and(|foretagsform| foretagsform.kalenderar()),
            rakenskapsar: oversikt
                .ar
                .iter()
                .map(|ar| RakenskapsarOutputYear {
                    start: ar.period.start.to_string(),
                    slut: ar.period.slut.to_string(),
                    status: if ar.stangt.is_some() {
                        "stängt"
                    } else {
                        "öppet"
                    },
                    forsta: ar.forsta,
                    stangt_at: ar.stangt.as_ref().map(|stangt| stangt.at.to_string()),
                })
                .collect(),
        };
        let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
        result.structured_content = Some(json!(output));
        Ok(result)
    }

    /// Visar kontoplanen för ett av användarens företag: källan, kontogrupperna och kontona med nummer, namn, om de är aktiva och om de är egna, och antalet förslag som väntar. Kontoplanen börjar som ett urval ur BAS 2026 för aktiebolag. Konton som saknas och andra ändringar föreslås med propose_kontoandringar och godkänns av användaren i webben. Utan klass och sok kommer alla konton, men har svaret fler än 180 konton ber toolet om klass eller sok. Inaktiva konton kommer bara med inaktiva. organisation_id är id:t från list_organisations.
    #[tool(
        name = "list_konton",
        title = "Kontoplan",
        annotations(title = "Kontoplan", read_only_hint = true, open_world_hint = false),
        output_schema = rmcp::handler::server::tool::schema_for_output::<KontonOutput>()
    )]
    async fn list_konton(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<KontonInput>,
    ) -> Result<CallToolResult, String> {
        let access = access(&parts, "list_konton")?;
        let id = OrganisationId::parse(&input.organisation_id).ok_or(NOT_FOUND)?;
        let filter = Filter {
            // Ett värde utanför 1–8 räknas som alla kontoklasser, som på kontoplanens sida.
            klass: input
                .klass
                .map_or(Klass::Alla, |klass| Klass::parse(&klass.to_string())),
            sok: input.sok.unwrap_or_default(),
            inaktiva: input.inaktiva.unwrap_or(false),
        };
        const READ_ERROR: &str = "Kontoplanen gick inte att läsa. Orsaken står i Mayas logg.";
        let vy = match Kontoplan::new(&self.db, self.clock.clone())
            .read(access.user, &id, &filter)
            .await
        {
            Ok(vy) => vy,
            Err(kontoplan::Error::NotFound) => return Err(NOT_FOUND.to_owned()),
            Err(read_error) => {
                // Orsaken hör hemma i loggen, inte hos klienten.
                error!(organisation_id = %id, "{read_error}");
                return Err(READ_ERROR.to_owned());
            }
        };
        let Some(kontoplanen) = vy.kontoplan else {
            let mut result =
                CallToolResult::success(vec![ContentBlock::text(self.no_kontoplan(&id))]);
            result.structured_content = Some(json!(KontonOutput {
                kontoplan: None,
                kontogrupper: Vec::new(),
                konton: Vec::new(),
                forslag_som_vantar: 0,
            }));
            return Ok(result);
        };
        // Risk R5: utan klass och sok får svaret högst KONTON_MAX konton.
        if filter.klass == Klass::Alla
            && filter.sok.trim().is_empty()
            && kontoplanen.konton.len() > KONTON_MAX
        {
            let per_klass = (1..=8u8)
                .map(|klass| {
                    format!(
                        "{klass}: {}",
                        tal(kontoplanen.antal.per_klass[usize::from(klass - 1)])
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Kontoplanen har för många konton för ett svar utan klass eller sok: {} konton, och gränsen är {KONTON_MAX}. Ange klass (1–8) eller sok, ett kontonummer från början eller en del av namnet. Konton per kontoklass: {per_klass}.",
                tal(kontoplanen.konton.len())
            ));
        }
        let vantar = match Forslag::new(&self.db, self.clock.clone())
            .read(access.user, &id)
            .await
        {
            Ok(vy) => vy.vantar.len(),
            Err(forslag::Error::NotFound) => return Err(NOT_FOUND.to_owned()),
            Err(read_error) => {
                error!(organisation_id = %id, "{read_error}");
                return Err(READ_ERROR.to_owned());
            }
        };
        let mut lines = vec![konton_header(&kontoplanen, vantar)];
        for konto in &kontoplanen.konton {
            let mut line = format!("{} {}", konto.nummer, konto.namn);
            if !konto.aktiv {
                line.push_str(", inaktivt");
            }
            if !konto.fran_urvalet {
                line.push_str(", eget konto");
            }
            lines.push(line);
        }
        let mut result = CallToolResult::success(vec![ContentBlock::text(lines.join("\n"))]);
        result.structured_content = Some(json!(KontonOutput::new(&kontoplanen, vantar)));
        Ok(result)
    }

    /// Föreslår ändringar i kontoplanen för ett av användarens företag: lägga till konton, byta namn, inaktivera, aktivera och ta bort. Förslaget sparas med en motivering. Inget ändras förrän användaren har godkänt förslaget på <issuer>/foretag/<id>/kontoplan. Kontonamn skrivs på svenska, som resten av kontoplanen. Ett förslag där någon ändring inte går att göra sparas inte, och svaret säger vilka ändringar det gäller. Läs kontoplanen med list_konton först. organisation_id är id:t från list_organisations.
    #[tool(
        name = "propose_kontoandringar",
        title = "Föreslå ändringar i kontoplanen",
        annotations(
            title = "Föreslå ändringar i kontoplanen",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        ),
        output_schema = rmcp::handler::server::tool::schema_for_output::<ForslagOutput>()
    )]
    async fn propose_kontoandringar(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ForslagInput>,
    ) -> Result<CallToolResult, String> {
        let access = access(&parts, "propose_kontoandringar")?;
        require_propose(&access, "propose_kontoandringar")?;
        let id = OrganisationId::parse(&input.organisation_id).ok_or(NOT_FOUND)?;
        let nytt = NyttForslag {
            motivering: input.motivering,
            andringar: input
                .andringar
                .into_iter()
                .map(|andring| NyAndring {
                    typ: andring.typ.into(),
                    nummer: andring.nummer,
                    namn: andring.namn,
                })
                .collect(),
        };
        let avsandare = self.avsandare(&access, &id).await?;
        let forslaget = match Forslag::new(&self.db, self.clock.clone())
            .create(access.user, &id, &nytt, &avsandare)
            .await
        {
            Ok(forslaget) => forslaget,
            Err(forslag::Error::NotFound) => return Err(NOT_FOUND.to_owned()),
            Err(forslag::Error::NoKontoplan) => return Err(self.no_kontoplan(&id)),
            Err(forslag::Error::TooMany) => {
                return Err(too_many());
            }
            Err(forslag::Error::Invalid(ogiltigt)) => {
                return Err(invalid_text(&ogiltigt, &nytt.andringar));
            }
            Err(save_error) => {
                // Orsaken hör hemma i loggen, inte hos klienten.
                error!(organisation_id = %id, "{save_error}");
                return Err(SAVE_ERROR.to_owned());
            }
        };
        let url = format!(
            "{}/foretag/{id}/kontoplan#forslag-{}",
            self.issuer, forslaget.id
        );
        let mut result = CallToolResult::success(vec![ContentBlock::text(format!(
            "Förslaget är sparat och väntar på godkännande. Inget i kontoplanen har ändrats. Användaren godkänner eller avvisar det på {url}."
        ))]);
        result.structured_content = Some(json!(ForslagOutput {
            id: forslaget.id,
            status: forslaget.status.as_str(),
            url,
        }));
        Ok(result)
    }

    /// Visar leverantörerna för ett av användarens företag: leverantörsnummer, namn, land, organisationsnummer, momsregistreringsnummer, betalkonton, betalningsvillkor och om de är aktiva, och antalet förslag som väntar. Numren är kontrollerade som rätt skrivna men inte mot någon annan källa. Ett personnummer lämnas inte ut, och sok träffar det inte. Nya leverantörer och ändringar föreslås med propose_leverantor och godkänns av användaren på <issuer>/foretag/<id>/leverantorer. Svaret har högst 50 leverantörer, och med fler än en leverantör högst två betalkonton per leverantör, det förvalda först. Använd sok för att hitta fler. Inaktiva leverantörer kommer bara med inaktiva. organisation_id är id:t från list_organisations.
    #[tool(
        name = "list_leverantorer",
        title = "Leverantörer",
        annotations(title = "Leverantörer", read_only_hint = true, open_world_hint = false),
        output_schema = rmcp::handler::server::tool::schema_for_output::<LeverantorerOutput>()
    )]
    async fn list_leverantorer(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(UtanEko(input)): Parameters<UtanEko<LeverantorerInput>>,
    ) -> Result<CallToolResult, String> {
        let access = access(&parts, "list_leverantorer")?;
        let id = OrganisationId::parse(&input.organisation_id).ok_or(NOT_FOUND)?;
        const READ_ERROR: &str = "Leverantörerna gick inte att läsa. Orsaken står i Mayas logg.";
        let filter = leverantor::Filter {
            sok: input.sok.unwrap_or_default(),
            inaktiva: input.inaktiva.unwrap_or(false),
        };
        let lista = match Leverantorer::new(&self.db, self.clock.clone())
            .list_utan_personnummer(access.user, &id, &filter)
            .await
        {
            Ok(lista) => lista,
            Err(leverantor::Error::NotFound) => return Err(NOT_FOUND.to_owned()),
            Err(read_error) => {
                // Orsaken hör hemma i loggen, inte hos klienten.
                error!(organisation_id = %id, "{read_error}");
                return Err(READ_ERROR.to_owned());
            }
        };
        let vantar = match leverantorforslag::Forslag::new(&self.db, self.clock.clone())
            .read(access.user, &id)
            .await
        {
            Ok(vy) => vy.vantar.len(),
            Err(leverantorforslag::Error::NotFound) => return Err(NOT_FOUND.to_owned()),
            Err(read_error) => {
                error!(organisation_id = %id, "{read_error}");
                return Err(READ_ERROR.to_owned());
            }
        };
        // Krav M30: en ensam leverantör visas med alla betalkonton.
        let traffar = lista.leverantorer.len();
        let max = if traffar == 1 {
            usize::MAX
        } else {
            BETALKONTON_MAX
        };
        let visas = &lista.leverantorer[..traffar.min(LEVERANTORER_MAX)];
        let text = if lista.totalt == 0 {
            format!(
                "Företaget har inga leverantörer i Maya än. Användaren registrerar dem på {}/foretag/{id}/leverantorer, och de kan föreslås med propose_leverantor. {}",
                self.issuer,
                vantar_text(vantar)
            )
        } else {
            let mut lines = vec![leverantorer_header(&lista, visas.len(), vantar)];
            lines.extend(visas.iter().map(|l| leverantor_rad(l, max)));
            if traffar > visas.len() {
                let fler = traffar - visas.len();
                lines.push(format!(
                    "{} {} till visas inte. Använd sok för att hitta dem.",
                    tal(fler),
                    if fler == 1 {
                        "leverantör"
                    } else {
                        "leverantörer"
                    }
                ));
            }
            if visas.iter().any(|l| l.betalkonton.len() > max) {
                lines.push("Alla betalkonton visas när sok ger en enda leverantör.".to_owned());
            }
            lines.join("\n")
        };
        let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
        result.structured_content = Some(json!(LeverantorerOutput {
            leverantorer: visas
                .iter()
                .map(|l| LeverantorOutput::new(l, max))
                .collect(),
            antal_leverantorer: lista.totalt,
            antal_inaktiva: lista.inaktiva,
            antal_traffar: traffar,
            forslag_som_vantar: vantar,
        }));
        Ok(result)
    }

    /// Föreslår en ny leverantör, eller en ändring av en som finns, för ett av användarens företag. Inget ändras förrän användaren har godkänt förslaget på <issuer>/foretag/<id>/leverantorer. Sök först med list_leverantorer, så att leverantören inte finns redan. Utan nummer föreslås en ny leverantör, och då krävs namn och land. Med nummer föreslås en ändring: en uppgift som utelämnas ändras inte, och en tom sträng tömmer den. Betalkonton läggs till, tas bort eller görs till förvalda med betalkonton. Numren skrivs som på fakturan och gissas aldrig. Motiveringen skrivs på svenska och säger var uppgifterna kommer från. Ett förslag med något fel sparas inte, och svaret säger vad som är fel. organisation_id är id:t från list_organisations.
    #[tool(
        name = "propose_leverantor",
        title = "Föreslå leverantör",
        annotations(
            title = "Föreslå leverantör",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        ),
        output_schema = rmcp::handler::server::tool::schema_for_output::<ForslagOutput>()
    )]
    async fn propose_leverantor(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(UtanEko(input)): Parameters<UtanEko<LeverantorForslagInput>>,
    ) -> Result<CallToolResult, String> {
        let access = access(&parts, "propose_leverantor")?;
        require_propose(&access, "propose_leverantor")?;
        let id = OrganisationId::parse(&input.organisation_id).ok_or(NOT_FOUND)?;
        let uppgifter: BTreeMap<Uppgift, String> = [
            (Uppgift::Namn, input.namn),
            (Uppgift::Land, input.land),
            (Uppgift::Organisationsnummer, input.organisationsnummer),
            (
                Uppgift::Momsregistreringsnummer,
                input.momsregistreringsnummer,
            ),
            (Uppgift::Adress, input.adress),
            (Uppgift::Postnummer, input.postnummer),
            (Uppgift::Ort, input.ort),
            (Uppgift::Epost, input.epost),
            (Uppgift::Betalningsvillkor, input.betalningsvillkor),
        ]
        .into_iter()
        .filter_map(|(uppgift, text)| Some((uppgift, text?)))
        .collect();
        let nytt = leverantorforslag::NyttForslag {
            motivering: input.motivering,
            nummer: input.nummer,
            uppgifter,
            betalkonton: input
                .betalkonton
                .unwrap_or_default()
                .into_iter()
                .map(NyKontoandring::from)
                .collect(),
        };
        let avsandare = self.avsandare(&access, &id).await?;
        let sparat = match leverantorforslag::Forslag::new(&self.db, self.clock.clone())
            .create(access.user, &id, &nytt, &avsandare)
            .await
        {
            Ok(sparat) => sparat,
            Err(leverantorforslag::Error::NotFound) => return Err(NOT_FOUND.to_owned()),
            Err(leverantorforslag::Error::TooMany) => return Err(inte_sparat(vec![too_many()])),
            Err(leverantorforslag::Error::Invalid(ogiltigt)) => {
                let land = self.forslagets_land(&access, &id, &nytt).await?;
                return Err(inte_sparat(leverantor_fel(&ogiltigt, &nytt, &land)));
            }
            Err(save_error) => {
                // Orsaken hör hemma i loggen, inte hos klienten.
                error!(organisation_id = %id, "{save_error}");
                return Err(SAVE_ERROR.to_owned());
            }
        };
        let url = format!(
            "{}/foretag/{id}/leverantorer#forslag-{}",
            self.issuer, sparat.id
        );
        let mut result = CallToolResult::success(vec![ContentBlock::text(format!(
            "Förslaget är sparat och väntar på godkännande. Inget i leverantörsregistret har ändrats. Användaren godkänner eller avvisar det på {url}."
        ))]);
        result.structured_content = Some(json!(ForslagOutput {
            id: sparat.id,
            status: sparat.status.as_str(),
            url,
        }));
        Ok(result)
    }

    /// Visar Mayas systemstatus: programversion, schemaversion, databasens id och när databasen skapades.
    #[tool(
        name = "system_status",
        annotations(title = "Systemstatus", read_only_hint = true, open_world_hint = false)
    )]
    async fn system_status(
        &self,
        Extension(parts): Extension<Parts>,
    ) -> Result<Json<SystemStatusOutput>, String> {
        access(&parts, "system_status")?;
        let status = system_status(&self.db).await.map_err(|error| {
            // Orsaken hör hemma i loggen, inte hos klienten.
            error!("{error}");
            "Statusen gick inte att läsa ur databasen. Orsaken står i Mayas logg.".to_owned()
        })?;
        Ok(Json(SystemStatusOutput {
            version: status.version,
            schema_version: status.schema_version,
            instance_id: status.instance_id,
            created_at: status.created_at.to_string(),
        }))
    }
}

impl MayaMcp {
    /// Avsändaren av ett förslag, med programmets namn som det står i oauth_client nu (krav M25 i
    /// spec 006 och M36 i spec 007).
    async fn avsandare(&self, access: &Access, id: &OrganisationId) -> Result<Avsandare, String> {
        let client = self
            .oauth
            .client(&access.client_id)
            .await
            .map_err(|read_error| {
                error!(organisation_id = %id, "{read_error}");
                SAVE_ERROR.to_owned()
            })?;
        Ok(Avsandare {
            grant_id: access.grant.0,
            client_id: access.client_id.clone(),
            client_name: client.and_then(|client| client.name),
        })
    }

    /// Landskoden som uppgifterna i förslaget prövades mot, för texten om vad
    /// momsregistreringsnumret ska börja med: förslagets, eller leverantörens.
    async fn forslagets_land(
        &self,
        access: &Access,
        id: &OrganisationId,
        nytt: &leverantorforslag::NyttForslag,
    ) -> Result<String, String> {
        if let Some(land) = nytt.uppgifter.get(&Uppgift::Land) {
            return Ok(land.trim().to_owned());
        }
        let Some(nummer) = nytt.nummer else {
            return Ok(String::new());
        };
        match Leverantorer::new(&self.db, self.clock.clone())
            .leverantor(access.user, id, nummer)
            .await
        {
            Ok(vy) => Ok(vy.leverantor.land),
            // Förslaget har redan felet att leverantören inte finns.
            Err(leverantor::Error::Gone) => Ok(String::new()),
            Err(read_error) => {
                error!(organisation_id = %id, "{read_error}");
                Err(SAVE_ERROR.to_owned())
            }
        }
    }

    /// Texten när företaget saknar kontoplan (krav M20 och M23 i spec 006).
    fn no_kontoplan(&self, id: &OrganisationId) -> String {
        format!(
            "Företaget har ingen kontoplan i Maya än. Användaren skapar den på {}/foretag/{id}/kontoplan/ny.",
            self.issuer
        )
    }
}

/// Ett tal med blanksteg mellan tusental, "1 000".
fn tal(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

/// Första raden i svaret från list_konton (krav M20 i spec 006), till exempel "BAS 2026, urval
/// för aktiebolag, 131 konton, varav 1 inaktivt, visar 12. 1 förslag väntar på godkännande."
fn konton_header(kontoplanen: &Kontoplanen, vantar: usize) -> String {
    let totalt = kontoplanen.totalt;
    let mut header = format!(
        "BAS 2026, urval för aktiebolag, {} {}",
        tal(totalt),
        if totalt == 1 { "konto" } else { "konton" }
    );
    if kontoplanen.inaktiva > 0 {
        header.push_str(&format!(
            ", varav {} {}",
            tal(kontoplanen.inaktiva),
            if kontoplanen.inaktiva == 1 {
                "inaktivt"
            } else {
                "inaktiva"
            }
        ));
    }
    if kontoplanen.konton.len() != totalt {
        header.push_str(&format!(", visar {}", tal(kontoplanen.konton.len())));
    }
    format!("{header}. {}", vantar_text(vantar))
}

fn vantar_text(vantar: usize) -> String {
    match vantar {
        0 => "Inga förslag väntar på godkännande.".to_owned(),
        n => format!("{} förslag väntar på godkännande.", tal(n)),
    }
}

/// Första raden i svaret från list_leverantorer (krav M28 i spec 007), till exempel "12
/// leverantörer, varav 2 inaktiva, visar 3. Inga förslag väntar på godkännande."
fn leverantorer_header(lista: &leverantor::Lista, visas: usize, vantar: usize) -> String {
    let mut header = format!(
        "{} {}",
        tal(lista.totalt),
        if lista.totalt == 1 {
            "leverantör"
        } else {
            "leverantörer"
        }
    );
    if lista.inaktiva > 0 {
        header.push_str(&format!(
            ", varav {} {}",
            tal(lista.inaktiva),
            if lista.inaktiva == 1 {
                "inaktiv"
            } else {
                "inaktiva"
            }
        ));
    }
    if visas != lista.totalt {
        header.push_str(&format!(", visar {}", tal(visas)));
    }
    format!("{header}. {}", vantar_text(vantar))
}

/// Det som står i stället för ett nummer som är ett personnummer (krav M29 i spec 007).
const PERSONNUMMER: &str = "personnummer visas inte";

/// En leverantör i svaret från list_leverantorer, med högst `max` betalkonton och numren som webben
/// visar dem (krav M28 och M29 i spec 007).
fn leverantor_rad(leverantor: &Leverantor, max: usize) -> String {
    let mut delar = vec![
        format!("{} {}", leverantor.nummer, leverantor.namn),
        land::land(&leverantor.land)
            .map_or(leverantor.land.as_str(), |land| land.namn)
            .to_owned(),
    ];
    let mut dolt = false;
    for uppgift in [
        Uppgift::Organisationsnummer,
        Uppgift::Momsregistreringsnummer,
    ] {
        if !leverantor.is_personnummer(uppgift) {
            delar.extend(leverantor.visat(uppgift));
        } else if !dolt {
            // Är båda numren personnummer är det samma, och texten står en gång.
            dolt = true;
            delar.push(PERSONNUMMER.to_owned());
        }
    }
    for konto in leverantor.betalkonton.iter().take(max) {
        let mut del = if konto.is_personnummer() {
            format!("{} {PERSONNUMMER}", konto.sort.namn())
        } else {
            konto.beskrivning()
        };
        if konto.forvalt {
            del.push_str(" (förvalt)");
        }
        delar.push(del);
    }
    match leverantor.betalkonton.len().saturating_sub(max) {
        0 => {}
        1 => delar.push("1 betalkonto till".to_owned()),
        fler => delar.push(format!("{} betalkonton till", tal(fler))),
    }
    if let Some(dagar) = leverantor.betalningsvillkor {
        delar.push(format!(
            "{dagar} {}",
            if dagar == 1 { "dag" } else { "dagar" }
        ));
    }
    if !leverantor.aktiv {
        delar.push("inaktiv".to_owned());
    }
    delar.join(", ")
}

/// Raderna med felen i ett förslag om en leverantör (krav M34 i spec 007). `land` är landskoden som
/// uppgifterna prövades mot. Ingen rad upprepar ett nummer som programmet skickade (krav M35).
fn leverantor_fel(
    ogiltigt: &leverantorforslag::Ogiltigt,
    nytt: &leverantorforslag::NyttForslag,
    land: &str,
) -> Vec<String> {
    let mut rows = Vec::new();
    match ogiltigt.motivering {
        Some(MotiveringFel::Missing) => rows.push("Motiveringen saknas.".to_owned()),
        Some(MotiveringFel::TooLong) => {
            rows.push("Motiveringen är längre än 2 000 tecken.".to_owned());
        }
        None => {}
    }
    if ogiltigt.leverantor_saknas {
        rows.push(format!(
            "Leverantör {} finns inte.",
            nytt.nummer.unwrap_or_default()
        ));
    }
    for uppgift in Uppgift::ALLA {
        let text = match &ogiltigt.uppgifter.organisationsnummer {
            Some(OrganisationsnummerProblem::Exists { nummer, namn, .. })
                if uppgift == Uppgift::Organisationsnummer =>
            {
                Some(format!(
                    "leverantör {nummer} {namn} har redan numret. Föreslå en ändring av den i stället."
                ))
            }
            _ => ogiltigt.uppgifter.text(uppgift, land),
        };
        rows.extend(text.map(|text| format!("{}: {text}", uppgift.rubrik())));
    }
    for (plats, fel) in &ogiltigt.betalkonton {
        match fel {
            KontoFel::Falt(errors) => {
                let sort = match nytt.betalkonton.get(plats.wrapping_sub(1)) {
                    Some(NyKontoandring::LaggTill { konto, .. }) => konto.sort,
                    _ => None,
                };
                let rubrik = sort.map_or("Betalkonto", Sort::rubrik);
                rows.extend(errors.texter().map(|text| format!("{rubrik}: {text}")));
            }
            KontoFel::FinnsInte => rows.push("Betalkontot finns inte på leverantören.".to_owned()),
            KontoFel::KraverNummer => rows.push("Betalkonto: ta_bort och gor_forvalt kräver nummer på en leverantör som finns.".to_owned()),
            KontoFel::Forvalt => rows.push("Betalkonto: det förvalda kontot kan bara tas bort om ett annat görs till förvalt i samma förslag.".to_owned()),
            KontoFel::FleraForvalda => rows.push("Betalkonto: bara ett konto kan vara förvalt.".to_owned()),
        }
    }
    if ogiltigt.andrar_inget {
        rows.push("Förslaget ändrar inget.".to_owned());
    }
    rows
}

/// Det största antalet rader med fel i svaret (krav M23 i spec 006).
const FEL_MAX: usize = 20;

/// Svaret för ett förslag som inte sparas: en rad per fel, högst 20 och sedan "och <n> till"
/// (krav M23 i spec 006).
fn invalid_text(ogiltigt: &Ogiltigt, andringar: &[NyAndring]) -> String {
    let mut rows: Vec<String> = ogiltigt
        .forslag
        .iter()
        .map(|fel| {
            match fel {
                ForslagFel::MotiveringSaknas => "Motiveringen saknas.",
                ForslagFel::MotiveringForLang => "Motiveringen är längre än 2 000 tecken.",
                ForslagFel::IngaAndringar => "Förslaget har inga ändringar.",
                ForslagFel::ForMangaAndringar => "Förslaget har fler än 100 ändringar.",
            }
            .to_owned()
        })
        .collect();
    for (plats, fel) in &ogiltigt.andringar {
        let nummer = andringar
            .get(plats.wrapping_sub(1))
            .map_or_else(String::new, |andring| andring.nummer.to_string());
        let orsak = match fel {
            AndringFel::Nummer => "ska vara fyra siffror mellan 1000 och 8999".to_owned(),
            AndringFel::FleraAndringar => "numret står i flera ändringar".to_owned(),
            AndringFel::Namn(NamnError::Missing) => "saknar namn".to_owned(),
            AndringFel::Namn(NamnError::TooLong) => "namnet är längre än 200 tecken".to_owned(),
            AndringFel::Namn(NamnError::Styrtecken) => {
                "namnet har radbrytningar eller andra styrtecken".to_owned()
            }
            AndringFel::Hinder(Hinder::FinnsRedan { namn, aktiv }) => {
                let inaktivt = if *aktiv { "" } else { ", inaktivt" };
                format!("finns redan ({namn}){inaktivt}")
            }
            AndringFel::Hinder(Hinder::FinnsInte) => "finns inte".to_owned(),
            AndringFel::Hinder(Hinder::RedanAktivt) => "är redan aktivt".to_owned(),
            AndringFel::Hinder(Hinder::RedanInaktivt) => "är redan inaktivt".to_owned(),
            AndringFel::Hinder(Hinder::HeterRedan { namn }) => format!("heter redan {namn}"),
        };
        rows.push(format!("Ändring {plats}: konto {nummer} {orsak}."));
    }
    inte_sparat(rows)
}

/// Felet för ett förslag som inte är sparat, med högst 20 rader.
fn inte_sparat(mut rows: Vec<String>) -> String {
    let more = rows.len().saturating_sub(FEL_MAX);
    rows.truncate(FEL_MAX);
    let mut lines = vec!["Förslaget är inte sparat.".to_owned()];
    lines.extend(rows);
    if more > 0 {
        lines.push(format!("och {} till.", tal(more)));
    }
    lines.join("\n")
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for MayaMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("maya", env!("CARGO_PKG_VERSION")))
    }
}
