//! Kontrollen framför `/mcp`: Origin och Host, token, scope och session-id (krav M7–M12), och
//! scope per tool (krav M24 i spec 006).

use std::{
    collections::HashMap,
    pin::Pin,
    sync::{Arc, Mutex},
};

use axum::{
    body::{Body, Bytes, HttpBody},
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header, uri::Authority},
    middleware::Next,
    response::{IntoResponse, Response},
};
use maya_core::{
    auth::{Url, UserId},
    oauth::{Access, OAuth, SCOPE_PROPOSE, SCOPE_READ, has_scope},
};
use rmcp::transport::streamable_http_server::session::{
    SessionManager, local::LocalSessionManager,
};
use serde_json::Value;
use tracing::{error, info};

use crate::mcp::OwnAddresses;

const SESSION_HEADER: &str = "mcp-session-id";
/// Scope som `/mcp` ber om i `401`, så att en ny klient ber om båda (krav O22).
const SCOPE_ALL: &str = "read propose";
/// Tools som skapar förslag och kräver `propose` (krav M24).
pub const PROPOSE_TOOLS: [&str; 2] = ["propose_kontoandringar", "propose_leverantor"];
/// Samma gräns för anropets storlek som rmcp har (`DEFAULT_MAX_REQUEST_BODY_BYTES`).
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub struct Bearer {
    oauth: OAuth,
    hosts: Vec<String>,
    origins: Vec<Origin>,
    /// `WWW-Authenticate` utan fel, och början på den med fel (krav M8).
    challenge: String,
    resource_metadata: String,
    /// Vilken användare som skapade varje MCP-session (krav M11).
    sessions: Arc<Mutex<HashMap<String, UserId>>>,
    session_manager: Arc<LocalSessionManager>,
}

/// En origin som schema, värd och port, med standardporten utskriven.
#[derive(Clone, PartialEq, Eq)]
struct Origin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl Origin {
    fn parse(value: &str) -> Option<Self> {
        let url = Url::parse(value).ok()?;
        Some(Self {
            scheme: url.scheme().to_owned(),
            host: normalize_host(url.host_str()?),
            port: url.port_or_known_default(),
        })
    }
}

/// Utan hakparenteser och med små bokstäver, som i rmcp.
fn normalize_host(host: &str) -> String {
    host.trim_matches(['[', ']']).to_ascii_lowercase()
}

impl Bearer {
    pub fn new(
        oauth: OAuth,
        own: &OwnAddresses,
        session_manager: Arc<LocalSessionManager>,
    ) -> Self {
        let resource_metadata = format!(
            "{}/.well-known/oauth-protected-resource/mcp",
            oauth.issuer()
        );
        Self {
            challenge: format!(
                r#"Bearer resource_metadata="{resource_metadata}", scope="{SCOPE_ALL}""#
            ),
            resource_metadata,
            hosts: own.hosts.iter().map(|host| normalize_host(host)).collect(),
            origins: own
                .origins
                .iter()
                .filter_map(|origin| Origin::parse(origin))
                .collect(),
            oauth,
            sessions: Arc::default(),
            session_manager,
        }
    }

    /// Krav M10 och M3 i spec 001: samma kontroll som rmcp gör inne i tjänsten, men före token.
    fn own_host_and_origin(&self, headers: &HeaderMap) -> bool {
        let host = headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok())
            .and_then(|host| Authority::try_from(host).ok())
            .is_some_and(|host| self.hosts.contains(&normalize_host(host.host())));
        let origin = match headers.get(header::ORIGIN) {
            None => true,
            Some(origin) => origin
                .to_str()
                .ok()
                .and_then(Origin::parse)
                .is_some_and(|origin| self.origins.contains(&origin)),
        };
        host && origin
    }

    fn unauthorized(&self, error: Option<&str>) -> Response {
        let value = match error {
            None => self.challenge.clone(),
            Some(error) => format!(
                r#"Bearer error="{error}", resource_metadata="{}", scope="{SCOPE_ALL}""#,
                self.resource_metadata
            ),
        };
        with_challenge(StatusCode::UNAUTHORIZED, &value)
    }

    /// `403` med de scopes som anropet kräver (krav M12 i spec 004 och M24).
    fn insufficient_scope(&self, scope: &str) -> Response {
        let value = format!(
            r#"Bearer error="insufficient_scope", scope="{scope}", resource_metadata="{}""#,
            self.resource_metadata
        );
        with_challenge(StatusCode::FORBIDDEN, &value)
    }

    /// Glömmer sessioner som rmcp inte längre har, så att listan inte växer.
    async fn forget_closed_sessions(&self) {
        let ids: Vec<String> = self
            .sessions
            .lock()
            .expect("ingen panik med låset")
            .keys()
            .cloned()
            .collect();
        for id in ids {
            if !self
                .session_manager
                .has_session(&id.as_str().into())
                .await
                .unwrap_or(false)
            {
                self.sessions
                    .lock()
                    .expect("ingen panik med låset")
                    .remove(&id);
            }
        }
    }
}

fn with_challenge(status: StatusCode, value: &str) -> Response {
    let mut response = status.into_response();
    if let Ok(value) = HeaderValue::from_str(value) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

/// Token läses bara ur headern, aldrig ur query eller innehåll (krav M7).
fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

pub async fn check(State(bearer): State<Bearer>, mut request: Request, next: Next) -> Response {
    if !bearer.own_host_and_origin(request.headers()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(token) = bearer_token(request.headers()) else {
        return bearer.unauthorized(None);
    };
    let access = match bearer.oauth.access(token).await {
        Ok(Some(access)) => access,
        Ok(None) => return bearer.unauthorized(Some("invalid_token")),
        Err(lookup_error) => {
            error!("token gick inte att läsa: {lookup_error}");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    if !has_scope(&access.scope, SCOPE_READ) {
        return bearer.insufficient_scope(SCOPE_READ);
    }

    // Krav M11: ett session-id hör till användaren som skapade sessionen. För en annan
    // användare svarar Maya som rmcp gör för ett okänt id.
    let session = request
        .headers()
        .get(SESSION_HEADER)
        .and_then(|id| id.to_str().ok())
        .map(str::to_owned);
    if let Some(id) = &session {
        let owner = bearer
            .sessions
            .lock()
            .expect("ingen panik med låset")
            .get(id)
            .copied();
        if owner.is_some_and(|owner| owner != access.user) {
            return session_not_found();
        }
    }

    // Krav M24: ett anrop av ett tool som skapar förslag kräver propose. Anropet läses här,
    // innan rmcp får det, och byggs sedan upp igen med samma bytes (risk R3).
    if request.method() == Method::POST && !has_scope(&access.scope, SCOPE_PROPOSE) {
        let (parts, body) = request.into_parts();
        let bytes = match read_body(body, MAX_BODY_BYTES).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
            Err(_) => return StatusCode::BAD_REQUEST.into_response(),
        };
        if let Some(tool) = propose_tool(&bytes) {
            info!(
                user_id = access.user.0,
                grant_id = access.grant.0,
                tool,
                "MCP-anropet kräver propose"
            );
            return bearer.insufficient_scope(SCOPE_ALL);
        }
        request = Request::from_parts(parts, Body::from(bytes));
    }

    let user = access.user;
    let method = request.method().clone();
    request.extensions_mut().insert::<Access>(access);
    let response = next.run(request).await;

    match session {
        None => {
            if let Some(id) = response
                .headers()
                .get(SESSION_HEADER)
                .and_then(|id| id.to_str().ok())
            {
                let id = id.to_owned();
                bearer.forget_closed_sessions().await;
                bearer
                    .sessions
                    .lock()
                    .expect("ingen panik med låset")
                    .insert(id, user);
            }
        }
        Some(id) if method == Method::DELETE && response.status().is_success() => {
            bearer
                .sessions
                .lock()
                .expect("ingen panik med låset")
                .remove(&id);
        }
        Some(_) => {}
    }
    response
}

/// Hela anropet, högst `limit` byte. `None` när det är större.
async fn read_body(mut body: Body, limit: usize) -> Result<Option<Bytes>, axum::Error> {
    let mut data = Vec::new();
    while let Some(frame) = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        let Ok(chunk) = frame?.into_data() else {
            continue;
        };
        if data.len() + chunk.len() > limit {
            return Ok(None);
        }
        data.extend_from_slice(&chunk);
    }
    Ok(Some(Bytes::from(data)))
}

/// Namnet på ett tool i [`PROPOSE_TOOLS`] som anropet vill köra, om det är ett `tools/call`
/// med ett sådant namn. Ett anrop som inte är JSON lämnas till rmcp, som svarar som förut.
fn propose_tool(bytes: &[u8]) -> Option<&'static str> {
    let message: Value = serde_json::from_slice(bytes).ok()?;
    let messages = match &message {
        Value::Array(messages) => messages.as_slice(),
        _ => std::slice::from_ref(&message),
    };
    messages.iter().find_map(|message| {
        if message.get("method")?.as_str()? != "tools/call" {
            return None;
        }
        let name = message.get("params")?.get("name")?.as_str()?;
        PROPOSE_TOOLS.into_iter().find(|tool| *tool == name)
    })
}

fn session_not_found() -> Response {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(Body::from("Not Found: Session not found"))
        .expect("svaret är giltigt")
}
