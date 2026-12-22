//! Sessionsgrinden. Ligger utanför hela routern, så att allt som inte uttryckligen är öppet
//! kräver en giltig session, även routes som läggs till senare (krav S10).

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use maya_core::auth::{Auth, Url};
use tracing::error;
use url::form_urlencoded;

/// Cookien med sessionens token (krav I4).
pub const SESSION_COOKIE: &str = "maya_session";

/// Vägarna som är öppna utan session, exakt dessa. En ny öppen väg kräver en ändring här.
const OPEN_PATHS: [&str; 4] = ["/logga-in", "/skapa-konto", "/healthz", "/mcp"];
const OPEN_PREFIXES: [&str; 3] = ["/api/auth/", "/pkg/", "/fonts/"];

/// Vägarna för OAuth som program anropar utan session (krav S18). De omdirigeras inte till den
/// offentliga adressen (S19).
const OAUTH_PATHS: [&str; 6] = [
    "/.well-known/oauth-protected-resource",
    "/.well-known/oauth-protected-resource/mcp",
    "/.well-known/oauth-authorization-server",
    "/oauth/register",
    "/oauth/token",
    "/oauth/revoke",
];

/// Vägarna som inte läser sessionscookien och därför inte kontrolleras mot `Origin` (krav S20).
/// `/mcp` har en egen kontroll av Origin och Host.
const ANY_ORIGIN: [&str; 4] = ["/mcp", "/oauth/register", "/oauth/token", "/oauth/revoke"];

/// Vägarna som inte omdirigeras till den offentliga adressen (krav S9 och S19).
fn any_host(path: &str) -> bool {
    matches!(path, "/healthz" | "/mcp") || OAUTH_PATHS.contains(&path)
}

#[derive(Clone)]
pub struct Gate {
    auth: Auth,
    /// Värd och port som webbläsaren ska använda, till exempel `localhost:3000`.
    authority: String,
    /// Den enda origin som godtas för POST, utom till `/mcp`.
    origin: String,
    public_url: Url,
}

impl Gate {
    pub fn new(auth: Auth, public_url: &Url) -> Self {
        let host = public_url.host_str().unwrap_or_default();
        let authority = match public_url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };
        Self {
            auth,
            authority,
            origin: public_url.origin().ascii_serialization(),
            public_url: public_url.clone(),
        }
    }
}

fn is_open(path: &str) -> bool {
    OPEN_PATHS.contains(&path)
        || OAUTH_PATHS.contains(&path)
        || OPEN_PREFIXES.iter().any(|prefix| path.starts_with(prefix))
}

fn is_server_function(path: &str) -> bool {
    path.starts_with("/api/")
}

/// Krav S21: ingen sida får läggas i en ram på en annan webbplats.
pub async fn gate(State(gate): State<Gate>, request: Request, next: Next) -> Response {
    let mut response = check(gate, request, next).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    response
}

async fn check(gate: Gate, mut request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    let path_and_query = request
        .uri()
        .path_and_query()
        .map_or("/", |value| value.as_str())
        .to_owned();

    // Krav S9: ett annat värdnamn, till exempel 127.0.0.1, går till den offentliga adressen.
    if !any_host(&path) && !host_matches(request.headers(), &gate.authority) {
        let target = gate
            .public_url
            .join(&path_and_query)
            .map_or_else(|_| gate.public_url.to_string(), |url| url.to_string());
        return redirect(StatusCode::PERMANENT_REDIRECT, &target);
    }

    // Krav S12: förfalskade anrop från andra webbplatser, till server functions och till
    // formulären.
    if request.method() == Method::POST
        && !ANY_ORIGIN.contains(&path.as_str())
        && request
            .headers()
            .get(header::ORIGIN)
            .is_some_and(|origin| origin.as_bytes() != gate.origin.as_bytes())
    {
        return StatusCode::FORBIDDEN.into_response();
    }

    let token = CookieJar::from_headers(request.headers())
        .get(SESSION_COOKIE)
        .map(|cookie| cookie.value().to_owned());
    let session = match token {
        Some(token) => match gate.auth.session(&token).await {
            Ok(session) => session,
            Err(lookup_error) => {
                error!("sessionen gick inte att läsa: {lookup_error}");
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        },
        None => None,
    };

    // Krav W17: /logga-in leder vidare när den inte behövs.
    if path == "/logga-in" && request.method() == Method::GET {
        if session.is_some() {
            let next = request
                .uri()
                .query()
                .and_then(|query| {
                    form_urlencoded::parse(query.as_bytes())
                        .find(|(key, _)| key == "next")
                        .map(|(_, value)| value.into_owned())
                })
                .unwrap_or_default();
            return redirect(StatusCode::SEE_OTHER, &maya_app::auth::safe_next(&next));
        }
        match gate.auth.has_users().await {
            Ok(false) => return redirect(StatusCode::SEE_OTHER, "/skapa-konto"),
            Ok(true) => {}
            Err(lookup_error) => {
                error!("användarna gick inte att läsa: {lookup_error}");
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        }
    }

    let open = is_open(&path);
    match session {
        Some(session) => {
            request.extensions_mut().insert(session);
            let mut response = next.run(request).await;
            if !open {
                // Krav S13: en sida med inloggad data ska inte ligga kvar i en cache.
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            }
            response
        }
        None if open => next.run(request).await,
        // Krav O19: "Avbryt" utan session leder till inloggningen med formulärets värden, och
        // bara handlern har dem.
        None if path == "/oauth/authorize" && request.method() == Method::POST => {
            next.run(request).await
        }
        // Krav S11: en server function svarar 401 utan innehåll.
        None if is_server_function(&path) => StatusCode::UNAUTHORIZED.into_response(),
        None => {
            let next_param: String =
                form_urlencoded::byte_serialize(path_and_query.as_bytes()).collect();
            redirect(
                StatusCode::SEE_OTHER,
                &format!("/logga-in?next={next_param}"),
            )
        }
    }
}

fn host_matches(headers: &HeaderMap, authority: &str) -> bool {
    headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .is_some_and(|host| host.eq_ignore_ascii_case(authority))
}

fn redirect(status: StatusCode, location: &str) -> Response {
    Response::builder()
        .status(status)
        .header(header::LOCATION, location)
        .body(Body::empty())
        .expect("svaret är giltigt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_paths_are_exactly_those_in_s10() {
        for open in [
            "/logga-in",
            "/skapa-konto",
            "/api/auth/start_login",
            "/healthz",
            "/mcp",
            "/pkg/maya.wasm",
            "/fonts/inter-latin.woff2",
            "/.well-known/oauth-protected-resource",
            "/.well-known/oauth-protected-resource/mcp",
            "/.well-known/oauth-authorization-server",
            "/oauth/register",
            "/oauth/token",
            "/oauth/revoke",
        ] {
            assert!(is_open(open), "{open}");
        }
        for closed in [
            "/",
            "/konto",
            "/logga-in/x",
            "/api/system_status",
            "/api/authx",
            "/healthz/",
            "/pkgx",
            "/finns/inte",
            "/oauth/authorize",
            "/api/oauth/start",
            "/.well-known/oauth-protected-resource/mcp/x",
            "/.well-known/x",
            "/oauth/",
        ] {
            assert!(!is_open(closed), "{closed}");
        }
    }
}
