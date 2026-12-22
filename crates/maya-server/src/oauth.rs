//! De öppna endpoints för OAuth: metadata, registrering, token och återkallning (krav O1–O4,
//! C1–C7, O13–O17). Översätter mellan HTTP och kärnan och innehåller ingen egen logik.

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State, rejection::FormRejection},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use maya_core::oauth::{ClientRegistration, OAuth, RegisterError, SCOPE_READ, TokenError, Tokens};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::error;

/// Största registrering som tas emot (krav C7).
const REGISTRATION_LIMIT: usize = 16 * 1024;

pub fn routes(oauth: OAuth) -> Router {
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(resource_metadata),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(server_metadata),
        )
        .route(
            "/oauth/register",
            post(register).layer(DefaultBodyLimit::max(REGISTRATION_LIMIT)),
        )
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke))
        .with_state(oauth)
}

/// Resursens metadata enligt RFC 9728 (krav O2).
async fn resource_metadata(State(oauth): State<OAuth>) -> Response {
    Json(json!({
        "resource": oauth.resource(),
        "authorization_servers": [oauth.issuer()],
        "scopes_supported": [SCOPE_READ],
        "bearer_methods_supported": ["header"],
        "resource_name": "Maya",
    }))
    .into_response()
}

/// Auktoriseringsserverns metadata enligt RFC 8414 (krav O3 och O4).
async fn server_metadata(State(oauth): State<OAuth>) -> Response {
    let issuer = oauth.issuer();
    Json(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/oauth/authorize"),
        "token_endpoint": format!("{issuer}/oauth/token"),
        "registration_endpoint": format!("{issuer}/oauth/register"),
        "revocation_endpoint": format!("{issuer}/oauth/revoke"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": [SCOPE_READ],
        "authorization_response_iss_parameter_supported": true,
    }))
    .into_response()
}

/// Registrering enligt RFC 7591 (krav C1–C7). Bara namnet och adresserna läses, övriga fält
/// ersätts av värdena i C3.
async fn register(State(oauth): State<OAuth>, body: Bytes) -> Response {
    let Ok(Value::Object(fields)) = serde_json::from_slice::<Value>(&body) else {
        return client_error(StatusCode::BAD_REQUEST, "invalid_client_metadata");
    };
    let redirect_uris = match fields.get("redirect_uris") {
        Some(Value::Array(uris)) => uris
            .iter()
            .map(|uri| uri.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>(),
        _ => None,
    };
    let Some(redirect_uris) = redirect_uris else {
        return client_error(StatusCode::BAD_REQUEST, "invalid_redirect_uri");
    };
    let registration = ClientRegistration {
        client_name: fields
            .get("client_name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        redirect_uris,
    };
    match oauth.register(registration).await {
        Ok(client) => {
            let mut body = json!({
                "client_id": client.id,
                "client_id_issued_at": client.created_at.as_second(),
                "redirect_uris": client.redirect_uris,
                "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
            });
            if let Some(name) = client.name {
                body["client_name"] = Value::String(name);
            }
            (StatusCode::CREATED, Json(body)).into_response()
        }
        Err(RegisterError::InvalidRedirectUri) => {
            client_error(StatusCode::BAD_REQUEST, "invalid_redirect_uri")
        }
        Err(RegisterError::TooMany) => StatusCode::TOO_MANY_REQUESTS.into_response(),
        Err(RegisterError::OAuth(oauth_error)) => {
            error!("klienten gick inte att registrera: {oauth_error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Fälten i ett anrop till `/oauth/token` och `/oauth/revoke`. Ett fält som står två gånger
/// ger ett fel när formuläret läses, så det blir `invalid_request` (RFC 6749 avsnitt 3.2).
#[derive(Deserialize)]
struct TokenForm {
    grant_type: Option<String>,
    code: Option<String>,
    client_id: Option<String>,
    code_verifier: Option<String>,
    resource: Option<String>,
    refresh_token: Option<String>,
    scope: Option<String>,
    token: Option<String>,
}

/// `/oauth/token` med formulär (krav O13–O16).
async fn token(
    State(oauth): State<OAuth>,
    form: Result<axum::Form<TokenForm>, FormRejection>,
) -> Response {
    let Ok(axum::Form(form)) = form else {
        return token_error(TokenError::InvalidRequest);
    };
    let result = match form.grant_type.as_deref() {
        None => Err(TokenError::InvalidRequest),
        Some("authorization_code") => match (&form.code, &form.client_id, &form.code_verifier) {
            (Some(code), Some(client_id), Some(verifier)) => {
                oauth
                    .exchange_code(code, client_id, verifier, form.resource.as_deref())
                    .await
            }
            _ => Err(TokenError::InvalidRequest),
        },
        Some("refresh_token") => match (&form.refresh_token, &form.client_id) {
            (Some(refresh_token), Some(client_id)) => {
                oauth
                    .refresh(refresh_token, client_id, form.scope.as_deref())
                    .await
            }
            _ => Err(TokenError::InvalidRequest),
        },
        Some(_) => Err(TokenError::UnsupportedGrantType),
    };
    match result {
        Ok(tokens) => no_store(StatusCode::OK, tokens_json(&tokens)),
        Err(token_error) => self::token_error(token_error),
    }
}

/// `/oauth/revoke` enligt RFC 7009 (krav O17). Svarar 200 även för en okänd token.
async fn revoke(
    State(oauth): State<OAuth>,
    form: Result<axum::Form<TokenForm>, FormRejection>,
) -> Response {
    let Ok(axum::Form(TokenForm {
        token: Some(token),
        client_id: Some(client_id),
        ..
    })) = form
    else {
        return token_error(TokenError::InvalidRequest);
    };
    match oauth.revoke(&token, &client_id).await {
        Ok(()) => StatusCode::OK.into_response(),
        Err(oauth_error) => {
            error!("token gick inte att återkalla: {oauth_error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn tokens_json(tokens: &Tokens) -> Value {
    json!({
        "access_token": tokens.access_token,
        "token_type": "Bearer",
        "expires_in": tokens.expires_in,
        "refresh_token": tokens.refresh_token,
        "scope": tokens.scope,
    })
}

/// Ett fel enligt OAuth 2.1 avsnitt 3.2.4, med headrarna i O15. Ett fel i servern loggas och
/// ger 500 utan orsak.
fn token_error(token_error: TokenError) -> Response {
    if let TokenError::Server(oauth_error) = &token_error {
        error!("token gick inte att ge: {oauth_error}");
        return no_store(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": "server_error" }),
        );
    }
    no_store(
        StatusCode::BAD_REQUEST,
        json!({ "error": token_error.code() }),
    )
}

/// Ett svar som inte får sparas i en cache (RFC 6749 avsnitt 5.1).
fn no_store(status: StatusCode, body: Value) -> Response {
    let mut response = (status, Json(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    response
}

fn client_error(status: StatusCode, error: &'static str) -> Response {
    (status, Json(json!({ "error": error }))).into_response()
}
