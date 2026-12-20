//! MCP-endpointen. Översätter mellan MCP och kärnan och innehåller ingen egen logik.

use std::{net::SocketAddr, sync::Arc};

use maya_core::{Database, system_status};
use rmcp::{
    Json, ServerHandler,
    handler::server::router::tool::ToolRouter,
    model::{Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use schemars::JsonSchema;
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use tracing::error;

/// Tjänsten för `/mcp`. `address` är serverns egen adress. Sessionerna stängs när `shutdown` avbryts.
pub fn service(
    db: Database,
    address: SocketAddr,
    shutdown: &CancellationToken,
) -> StreamableHttpService<MayaMcp, LocalSessionManager> {
    let hosts = own_hosts(address);
    let origins = hosts
        .iter()
        .map(|host| format!("http://{host}:{}", address.port()));
    // Hindrar en webbsida i användarens webbläsare från att anropa servern, direkt eller genom DNS rebinding.
    let config = StreamableHttpServerConfig::default()
        .with_allowed_origins(origins)
        .with_allowed_hosts(hosts)
        .with_cancellation_token(shutdown.child_token());
    StreamableHttpService::new(
        move || Ok(MayaMcp::new(db.clone())),
        Arc::new(LocalSessionManager::default()),
        config,
    )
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
    tool_router: ToolRouter<Self>,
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

// Endpointen kräver ingen inloggning. Inget tool som läser eller ändrar ekonomisk data får
// läggas till här innan OAuth2 finns, se krav M4 i spec 001.
#[tool_router(router = tool_router)]
impl MayaMcp {
    fn new(db: Database) -> Self {
        Self {
            db,
            tool_router: Self::tool_router(),
        }
    }

    /// Visar Mayas systemstatus: programversion, schemaversion, databasens id och när databasen skapades.
    #[tool(
        name = "system_status",
        annotations(title = "Systemstatus", read_only_hint = true, open_world_hint = false)
    )]
    async fn system_status(&self) -> Result<Json<SystemStatusOutput>, String> {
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
