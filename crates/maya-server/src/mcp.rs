//! MCP-endpointen. Översätter mellan MCP och kärnan och innehåller ingen egen logik.

use std::{net::SocketAddr, sync::Arc};

use axum::http::request::Parts;
use maya_core::{
    Database,
    auth::{Clock, Url},
    oauth::Access,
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
use serde::{Deserialize, Serialize};
use serde_json::json;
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
    clock: Clock,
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
        move || Ok(MayaMcp::new(db.clone(), clock.clone(), issuer.clone())),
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
    /// Dagens datum för räkenskapsåren, samma klocka som webben.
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

// Varje anrop har en token med scope read, kontrollerad i `bearer` (krav M7 och M12). Ett tool
// som ändrar något kräver en ny scope, se beslut B4.
#[tool_router(router = tool_router)]
impl MayaMcp {
    fn new(db: Database, clock: Clock, issuer: String) -> Self {
        let mut tool_router = Self::tool_router();
        // Beskrivningen har serverns offentliga adress (krav M15).
        if let Some(route) = tool_router.map.get_mut("list_rakenskapsar")
            && let Some(description) = &route.attr.description
        {
            route.attr.description = Some(description.replace("<issuer>", &issuer).into());
        }
        Self {
            db,
            clock,
            issuer,
            tool_router,
        }
    }

    /// Visar användarens företag i Maya: id, organisationsnummer, namn och när företaget registrerades. Id:t används med list_rakenskapsar.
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
        // Samma svar för ett okänt id, ett som inte är ett NanoID och en annan användares
        // företag (krav M17).
        const NOT_FOUND: &str =
            "Företaget finns inte i Maya, eller så har du inte tillgång till det.";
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

#[tool_handler(router = self.tool_router)]
impl ServerHandler for MayaMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("maya", env!("CARGO_PKG_VERSION")))
    }
}
