//! Kontrollen framför `/mcp`: Origin och Host, token, scope och session-id (krav M7–M12).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header, uri::Authority},
    middleware::Next,
    response::{IntoResponse, Response},
};
use maya_core::{
    auth::{Url, UserId},
    oauth::{OAuth, SCOPE_READ},
};
use rmcp::transport::streamable_http_server::session::{
    SessionManager, local::LocalSessionManager,
};
use tracing::error;

use crate::mcp::OwnAddresses;

const SESSION_HEADER: &str = "mcp-session-id";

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
                r#"Bearer resource_metadata="{resource_metadata}", scope="{SCOPE_READ}""#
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
                r#"Bearer error="{error}", resource_metadata="{}", scope="{SCOPE_READ}""#,
                self.resource_metadata
            ),
        };
        with_challenge(StatusCode::UNAUTHORIZED, &value)
    }

    fn insufficient_scope(&self) -> Response {
        let value = format!(
            r#"Bearer error="insufficient_scope", scope="{SCOPE_READ}", resource_metadata="{}""#,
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
    if !access.scope.split(' ').any(|scope| scope == SCOPE_READ) {
        return bearer.insufficient_scope();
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

    let user = access.user;
    let method = request.method().clone();
    request.extensions_mut().insert(access);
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

fn session_not_found() -> Response {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(Body::from("Not Found: Session not found"))
        .expect("svaret är giltigt")
}
