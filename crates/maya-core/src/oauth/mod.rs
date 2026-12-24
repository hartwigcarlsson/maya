//! OAuth 2.1 för MCP: klienter, godkännanden, koder och tokens.
//!
//! Maya är både auktoriseringsserver och resursserver. [`OAuth`] har allt som endpoints, sidan
//! "Ge tillgång" och kontrollen framför `/mcp` behöver. HTTP finns inte här.

mod client;
mod grant;
mod pkce;
mod token;

#[cfg(test)]
pub(crate) mod tests;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use webauthn_rs::prelude::Url;

pub use client::{
    Client, ClientRegistration, RegisterError, RegistrationLimit, check_redirect_uris, client_name,
    is_loopback,
};
pub(crate) use grant::end_for_passkey as end_grants_for_passkey;
pub use grant::{EndReason, GrantError, GrantId, GrantInfo};
pub use token::{Access, Purged, TokenError, Tokens};

use crate::{
    Database,
    auth::{Auth, Clock},
    organisation::Ids,
};

/// Läsa företag och systemstatus (krav B4 i spec 004).
pub const SCOPE_READ: &str = "read";
/// Föreslå ändringar, som användaren godkänner eller avvisar i Maya. Innefattar `read`
/// (krav O20 och O21).
pub const SCOPE_PROPOSE: &str = "propose";
/// Alla scopes, för `scopes_supported` (krav O20).
pub const SCOPES: [&str; 2] = [SCOPE_READ, SCOPE_PROPOSE];

/// Scope i en begäran som en mängd av `read` och `propose` i valfri ordning, sparad som
/// `read` eller `read propose` (krav O21). Saknas scope gäller `read`. Allt annat ger `None`.
pub fn parse_scope(scope: Option<&str>) -> Option<String> {
    let mut propose = false;
    for part in scope.unwrap_or_default().split_whitespace() {
        match part {
            SCOPE_READ => {}
            SCOPE_PROPOSE => propose = true,
            _ => return None,
        }
    }
    Some(if propose {
        format!("{SCOPE_READ} {SCOPE_PROPOSE}")
    } else {
        SCOPE_READ.to_owned()
    })
}

/// Om ett sparat scope har `wanted`.
pub fn has_scope(scope: &str, wanted: &str) -> bool {
    scope.split_whitespace().any(|part| part == wanted)
}

/// Varför något i OAuth inte gick.
#[derive(Debug, thiserror::Error)]
pub enum OAuthError {
    /// Godkännandet finns inte, hör till en annan användare eller har redan upphört.
    #[error("godkännandet finns inte")]
    NotFound,
    #[error("databasen: {0}")]
    Database(#[from] sqlx::Error),
    #[error("databasen innehåller ett ogiltigt värde: {0}")]
    Corrupt(String),
}

/// Värdena i en begäran till `/oauth/authorize`, som de kom.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthorizeParams {
    pub response_type: Option<String>,
    pub client_id: Option<String>,
    pub redirect_uri: Option<String>,
    pub state: Option<String>,
    pub scope: Option<String>,
    pub resource: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
}

impl AuthorizeParams {
    /// Värdena i en query eller i ett formulär, avkodade en gång. En parameter som står två
    /// gånger gör begäran ogiltig (RFC 6749 avsnitt 3.1), och då blir alla värden tomma, så
    /// att kontrollen visar felsidan. Okända parametrar räknas inte.
    pub fn from_query(query: &str) -> Self {
        let query = query.strip_prefix('?').unwrap_or(query);
        let mut params = Self::default();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            let Some(field) = params.field(&key) else {
                continue;
            };
            if field.is_some() {
                return Self::default();
            }
            *field = Some(value.into_owned());
        }
        params
    }

    /// Värdena som en query, i samma ordning varje gång.
    pub fn to_query(&self) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in self.pairs() {
            if let Some(value) = value {
                query.append_pair(key, value);
            }
        }
        query.finish()
    }

    /// Namnen och värdena, för formuläret "Avbryt" (O19).
    pub fn pairs(&self) -> [(&'static str, Option<&str>); 8] {
        [
            ("response_type", self.response_type.as_deref()),
            ("client_id", self.client_id.as_deref()),
            ("redirect_uri", self.redirect_uri.as_deref()),
            ("state", self.state.as_deref()),
            ("scope", self.scope.as_deref()),
            ("resource", self.resource.as_deref()),
            ("code_challenge", self.code_challenge.as_deref()),
            (
                "code_challenge_method",
                self.code_challenge_method.as_deref(),
            ),
        ]
    }

    fn field(&mut self, key: &str) -> Option<&mut Option<String>> {
        Some(match key {
            "response_type" => &mut self.response_type,
            "client_id" => &mut self.client_id,
            "redirect_uri" => &mut self.redirect_uri,
            "state" => &mut self.state,
            "scope" => &mut self.scope,
            "resource" => &mut self.resource,
            "code_challenge" => &mut self.code_challenge,
            "code_challenge_method" => &mut self.code_challenge_method,
            _ => return None,
        })
    }
}

/// En begäran som har gått igenom kontrollen i O6–O8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorizeRequest {
    pub client: Client,
    /// Adressen svaret skickas till, med porten som begäran hade.
    pub redirect_uri: String,
    pub state: Option<String>,
    pub scope: String,
    pub resource: String,
    pub code_challenge: String,
}

/// Varför en begäran inte gick igenom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestError {
    /// Klienten eller adressen är okänd: felsidan, och webbläsaren skickas aldrig vidare (O6).
    Page,
    /// Felet skickas till klienten: adressen med `error`, `state` och `iss` (O7 och O11).
    Redirect(String),
}

/// Ett nytt godkännande och adressen med koden som webbläsaren går till (O10).
#[derive(Clone, Debug)]
pub struct Granted {
    pub grant: GrantId,
    pub location: String,
}

/// OAuth för en databas och en offentlig adress.
#[derive(Clone)]
pub struct OAuth {
    auth: Auth,
    issuer: String,
    resource: String,
    ids: Ids,
    limit: Arc<Mutex<RegistrationLimit>>,
    codes: Arc<Mutex<HashMap<Vec<u8>, token::Code>>>,
}

impl OAuth {
    /// `public_url` ger issuer utan avslutande snedstreck och resursen `<issuer>/mcp` (O1).
    pub fn new(auth: Auth, public_url: &Url) -> Self {
        let issuer = public_url.as_str().trim_end_matches('/').to_owned();
        let resource = format!("{issuer}/mcp");
        Self {
            auth,
            issuer,
            resource,
            ids: Ids::default(),
            limit: Arc::default(),
            codes: Arc::default(),
        }
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub fn resource(&self) -> &str {
        &self.resource
    }

    pub fn auth(&self) -> &Auth {
        &self.auth
    }

    fn db(&self) -> &Database {
        self.auth.database()
    }

    fn clock(&self) -> &Clock {
        self.auth.clock()
    }

    /// Kontrollerar en begäran till `/oauth/authorize` enligt O6, O7 och O8.
    pub async fn check_request(
        &self,
        params: &AuthorizeParams,
    ) -> Result<AuthorizeRequest, RequestError> {
        let client = match params.client_id.as_deref() {
            Some(id) => self.client(id).await.map_err(|error| {
                tracing::error!("klienten gick inte att läsa: {error}");
                RequestError::Page
            })?,
            None => None,
        };
        let client = client.ok_or(RequestError::Page)?;
        let redirect_uri = match params.redirect_uri.as_deref() {
            Some(uri) => client
                .redirect_uris
                .iter()
                .any(|registered| redirect_uri_matches(registered, uri))
                .then(|| uri.to_owned()),
            None if client.redirect_uris.len() == 1 => Some(client.redirect_uris[0].clone()),
            None => None,
        }
        .ok_or(RequestError::Page)?;

        let state = params.state.clone();
        let fail = |error: &str| {
            RequestError::Redirect(redirect_with(
                &redirect_uri,
                &[
                    ("error", Some(error)),
                    ("state", state.as_deref()),
                    ("iss", Some(&self.issuer)),
                ],
            ))
        };
        if params.response_type.as_deref() != Some("code") {
            return Err(fail("unsupported_response_type"));
        }
        let Some(code_challenge) = params.code_challenge.clone().filter(|c| !c.is_empty()) else {
            return Err(fail("invalid_request"));
        };
        // Saknas metoden räknas den som plain, som inte godtas (O7).
        if params.code_challenge_method.as_deref() != Some(pkce::METHOD) {
            return Err(fail("invalid_request"));
        }
        let Some(scope) = parse_scope(params.scope.as_deref()) else {
            return Err(fail("invalid_scope"));
        };
        let resource = match params.resource.as_deref() {
            None => self.resource.clone(),
            Some(resource) if self.is_resource(resource) => self.resource.clone(),
            Some(_) => return Err(fail("invalid_target")),
        };
        Ok(AuthorizeRequest {
            client,
            redirect_uri,
            state,
            scope,
            resource,
            code_challenge,
        })
    }

    /// Adressen till klienten med `error=access_denied` när användaren avbryter (O19).
    pub fn denied(&self, request: &AuthorizeRequest) -> String {
        redirect_with(
            &request.redirect_uri,
            &[
                ("error", Some("access_denied")),
                ("state", request.state.as_deref()),
                ("iss", Some(&self.issuer)),
            ],
        )
    }

    /// Om `resource` är Mayas resurs. Schema och värd jämförs utan hänsyn till skiftläge (O7).
    fn is_resource(&self, resource: &str) -> bool {
        resource
            .parse::<Url>()
            .is_ok_and(|url| url.as_str() == self.resource)
    }
}

/// Om `uri` stämmer med en registrerad adress: tecken för tecken, utom porten för en
/// loopback-adress (O6).
fn redirect_uri_matches(registered: &str, uri: &str) -> bool {
    if registered == uri {
        return true;
    }
    let (Ok(mut registered), Ok(mut uri_url)) = (registered.parse::<Url>(), uri.parse::<Url>())
    else {
        return false;
    };
    if !is_loopback(&registered) || uri.contains('#') {
        return false;
    }
    if registered.set_port(None).is_err() || uri_url.set_port(None).is_err() {
        return false;
    }
    registered == uri_url
}

/// `base` med parametrarna tillagda i queryn. En adress med egen query behåller den.
fn redirect_with(base: &str, params: &[(&str, Option<&str>)]) -> String {
    let Ok(mut url) = base.parse::<Url>() else {
        return base.to_owned();
    };
    {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in params {
            if let Some(value) = value {
                pairs.append_pair(key, value);
            }
        }
    }
    url.to_string()
}
