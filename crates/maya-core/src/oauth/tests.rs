//! Tester av kärnan för klienter, godkännanden och tokens (krav Q2).

use jiff::SignedDuration;
use sqlx::Row;

use super::*;
use crate::auth::{
    Registered,
    soft_authenticator::SoftAuthenticator,
    tests::{ORIGIN, Setup, close, minutes},
};

/// `ORIGIN` som issuer, och resursen under den.
const RESOURCE: &str = "http://localhost:3000/mcp";
const CALLBACK: &str = "http://localhost:5555/callback";
/// En `code_verifier` och dess `code_challenge`, BASE64URL(SHA256(verifier)).
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r7wW1gFWFOEjXk";
const CHALLENGE: &str = "bwWFMyPfdG9qreDhH2lmftFx_dFeLDalzcT1gb_j68g";

pub struct Fixture {
    pub setup: Setup,
    pub oauth: OAuth,
}

impl Fixture {
    pub async fn new() -> Self {
        let setup = Setup::new().await;
        let oauth = OAuth::new(setup.auth.clone(), &ORIGIN.parse().unwrap());
        Self { setup, oauth }
    }

    pub async fn user(&self, name: &str, email: &str) -> (Registered, SoftAuthenticator) {
        let mut device = self.setup.device();
        let registered = self.setup.create_account(&mut device, name, email).await;
        (registered, device)
    }

    pub async fn client(&self, uris: &[&str]) -> Client {
        self.oauth
            .register(ClientRegistration {
                client_name: Some("Claude Code".to_owned()),
                redirect_uris: uris.iter().map(|uri| (*uri).to_owned()).collect(),
            })
            .await
            .unwrap()
    }

    /// En begäran till `/oauth/authorize` som går igenom.
    pub fn params(client: &Client) -> AuthorizeParams {
        AuthorizeParams {
            response_type: Some("code".to_owned()),
            client_id: Some(client.id.clone()),
            redirect_uri: Some(CALLBACK.to_owned()),
            state: Some("abc".to_owned()),
            scope: Some("read".to_owned()),
            resource: Some(RESOURCE.to_owned()),
            code_challenge: Some(CHALLENGE.to_owned()),
            code_challenge_method: Some("S256".to_owned()),
        }
    }

    /// Ett godkännande för `user` och `client`, och koden i adressen tillbaka till klienten.
    pub async fn grant(&self, user: &Registered, client: &Client) -> (GrantId, String) {
        let request = self
            .oauth
            .check_request(&Self::params(client))
            .await
            .unwrap();
        let granted = self
            .oauth
            .grant(user.user.id, user.passkey_id, &request)
            .await
            .unwrap();
        let code = code_in(&granted.location);
        (granted.grant, code)
    }

    /// Ett godkännande och dess första tokens.
    pub async fn tokens(&self, user: &Registered, client: &Client) -> (GrantId, Tokens) {
        let (grant, code) = self.grant(user, client).await;
        let tokens = self
            .oauth
            .exchange_code(&code, &client.id, VERIFIER, None)
            .await
            .unwrap();
        (grant, tokens)
    }

    pub async fn end_reason(&self, grant: GrantId) -> Option<String> {
        sqlx::query_scalar("SELECT end_reason FROM oauth_grant WHERE id = ?")
            .bind(grant.0)
            .fetch_one(self.setup.auth.database().read())
            .await
            .unwrap()
    }

    pub async fn execute(&self, statement: &'static str) -> Result<u64, sqlx::Error> {
        self.setup.execute(statement).await
    }

    pub fn advance(&self, duration: SignedDuration) {
        self.setup.advance(duration);
    }
}

fn code_in(location: &str) -> String {
    let url: Url = location.parse().unwrap();
    url.query_pairs()
        .find(|(key, _)| key == "code")
        .map(|(_, value)| value.into_owned())
        .unwrap()
}

fn query(location: &str) -> Vec<(String, String)> {
    let url: Url = location.parse().unwrap();
    url.query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect()
}

// ---------- D17 och D18: tabellerna går inte att tömma eller ändra i efterhand ----------

#[tokio::test]
async fn permanent_clients_and_grants() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (grant, _) = f.grant(&anna, &client).await;
    let _ = grant;

    for statement in [
        "DELETE FROM oauth_client",
        "DELETE FROM oauth_grant",
        "UPDATE oauth_client SET name = 'Annat'",
        "UPDATE oauth_client SET redirect_uris = '[\"http://localhost/x\"]'",
        "UPDATE oauth_grant SET user_id = user_id",
        "UPDATE oauth_grant SET client_id = client_id",
        "UPDATE oauth_grant SET scope = 'read write'",
        "UPDATE oauth_grant SET resource = 'http://example.com/mcp'",
        "UPDATE oauth_grant SET passkey_id = 99",
        "UPDATE oauth_grant SET created_at = '2020-01-01T00:00:00Z'",
    ] {
        let error = f.execute(statement).await.unwrap_err();
        assert!(
            error.to_string().contains("never") || error.to_string().contains("only"),
            "{statement}: {error}"
        );
    }

    // Senast använd går att ändra, och när och varför det upphörde sätts en gång.
    f.execute("UPDATE oauth_grant SET last_used_at = '2026-12-22T10:00:00Z'")
        .await
        .unwrap();
    f.execute("UPDATE oauth_grant SET ended_at = '2026-12-22T10:00:00Z', end_reason = 'revoked'")
        .await
        .unwrap();
    for statement in [
        "UPDATE oauth_grant SET ended_at = '2026-12-22T11:00:00Z', end_reason = 'expired'",
        "UPDATE oauth_grant SET end_reason = 'expired'",
    ] {
        let error = f.execute(statement).await.unwrap_err();
        assert!(
            error.to_string().contains("set once"),
            "{statement}: {error}"
        );
    }
}

#[tokio::test]
async fn permanent_foreign_keys_and_indexes() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let _ = f.grant(&anna, &client).await;

    for statement in [
        "INSERT INTO oauth_grant (user_id, client_id, scope, resource, passkey_id, created_at)
         VALUES (99, (SELECT id FROM oauth_client), 'read', 'r', 1, '2026-12-22T10:00:00Z')",
        "INSERT INTO oauth_grant (user_id, client_id, scope, resource, passkey_id, created_at)
         VALUES (1, 'AAAAAAAAAAAAAAAAAAAAA', 'read', 'r', 1, '2026-12-22T10:00:00Z')",
        "INSERT INTO oauth_token (token_hash, grant_id, kind, created_at, expires_at)
         VALUES (zeroblob(32), 99, 'access', '2026-12-22T10:00:00Z', '2026-12-22T11:00:00Z')",
    ] {
        let error = f.execute(statement).await.unwrap_err();
        assert!(
            error.to_string().contains("FOREIGN KEY"),
            "{statement}: {error}"
        );
    }

    let indexes: Vec<String> = sqlx::query_scalar(
        "SELECT group_concat(name || ':' || (SELECT group_concat(name) FROM pragma_index_info(l.name)))
         FROM pragma_index_list('oauth_token') AS l WHERE origin = 'c'",
    )
    .fetch_all(f.setup.auth.database().read())
    .await
    .unwrap();
    let indexes = indexes.join(",");
    assert!(
        indexes.contains("oauth_token_by_grant:grant_id"),
        "{indexes}"
    );
    assert!(
        indexes.contains("oauth_token_by_expiry:expires_at"),
        "{indexes}"
    );
}

// ---------- O6–O8: kontrollen av en begäran ----------

#[tokio::test]
async fn request_with_loopback_any_port() {
    let f = Fixture::new().await;
    let client = f.client(&[CALLBACK]).await;

    let mut params = Fixture::params(&client);
    params.redirect_uri = Some("http://localhost:6666/callback".to_owned());
    let request = f.oauth.check_request(&params).await.unwrap();
    assert_eq!(request.redirect_uri, "http://localhost:6666/callback");

    params.redirect_uri = Some("http://127.0.0.1:5555/callback".to_owned());
    assert!(matches!(
        f.oauth.check_request(&params).await,
        Err(RequestError::Page)
    ));

    let ipv6 = f.client(&["http://[::1]:1/cb"]).await;
    let mut params = Fixture::params(&ipv6);
    params.redirect_uri = Some("http://[::1]:2/cb".to_owned());
    assert!(f.oauth.check_request(&params).await.is_ok());
}

#[tokio::test]
async fn request_with_https_only_exact() {
    let f = Fixture::new().await;
    let client = f.client(&["https://assistent.example.com/callback"]).await;
    let mut params = Fixture::params(&client);

    params.redirect_uri = Some("https://assistent.example.com/callback".to_owned());
    assert!(f.oauth.check_request(&params).await.is_ok());
    for other in [
        "https://assistent.example.com:8443/callback",
        "https://assistent.example.com/annan",
        "https://assistent.example.com/callback#x",
        "https://assistent.example.com/callback?x=1",
    ] {
        params.redirect_uri = Some(other.to_owned());
        assert!(
            matches!(
                f.oauth.check_request(&params).await,
                Err(RequestError::Page)
            ),
            "{other}"
        );
    }
    // Med en enda adress får redirect_uri saknas.
    params.redirect_uri = None;
    let request = f.oauth.check_request(&params).await.unwrap();
    assert_eq!(
        request.redirect_uri,
        "https://assistent.example.com/callback"
    );
}

#[tokio::test]
async fn request_errors_for_the_page() {
    let f = Fixture::new().await;
    let client = f
        .client(&[CALLBACK, "https://assistent.example.com/callback"])
        .await;

    let mut params = Fixture::params(&client);
    params.client_id = Some("finns-inte".to_owned());
    assert!(matches!(
        f.oauth.check_request(&params).await,
        Err(RequestError::Page)
    ));
    params.client_id = None;
    assert!(matches!(
        f.oauth.check_request(&params).await,
        Err(RequestError::Page)
    ));

    let mut params = Fixture::params(&client);
    params.redirect_uri = None;
    assert!(matches!(
        f.oauth.check_request(&params).await,
        Err(RequestError::Page)
    ));
}

#[tokio::test]
async fn request_errors_go_to_the_client() {
    let f = Fixture::new().await;
    let client = f.client(&[CALLBACK]).await;
    type Change = fn(&mut AuthorizeParams);
    let cases: [(Change, &str); 6] = [
        (
            |p| p.response_type = Some("token".to_owned()),
            "unsupported_response_type",
        ),
        (|p| p.code_challenge = None, "invalid_request"),
        (
            |p| p.code_challenge_method = Some("plain".to_owned()),
            "invalid_request",
        ),
        (|p| p.code_challenge_method = None, "invalid_request"),
        (|p| p.scope = Some("write".to_owned()), "invalid_scope"),
        (
            |p| p.resource = Some("http://localhost:3000/annan".to_owned()),
            "invalid_target",
        ),
    ];
    for (change, error) in cases {
        let mut params = Fixture::params(&client);
        change(&mut params);
        let Err(RequestError::Redirect(location)) = f.oauth.check_request(&params).await else {
            panic!("{error}: inget fel till klienten");
        };
        assert!(
            location.starts_with("http://localhost:5555/callback?"),
            "{location}"
        );
        assert_eq!(
            query(&location),
            [
                ("error".to_owned(), error.to_owned()),
                ("state".to_owned(), "abc".to_owned()),
                ("iss".to_owned(), "http://localhost:3000".to_owned()),
            ],
            "{error}"
        );
    }
}

#[tokio::test]
async fn request_defaults_and_case() {
    let f = Fixture::new().await;
    let client = f.client(&[CALLBACK]).await;

    let mut params = Fixture::params(&client);
    params.resource = Some("HTTP://LOCALHOST:3000/mcp".to_owned());
    assert_eq!(
        f.oauth.check_request(&params).await.unwrap().resource,
        RESOURCE
    );

    params.resource = None;
    params.scope = None;
    let request = f.oauth.check_request(&params).await.unwrap();
    assert_eq!(request.resource, RESOURCE);
    assert_eq!(request.scope, "read");
    assert_eq!(f.oauth.issuer(), "http://localhost:3000");
    assert_eq!(f.oauth.resource(), RESOURCE);
}

// ---------- O21: scope är en mängd av read och propose ----------

#[tokio::test]
async fn scope_is_a_set() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let cases: [(Option<&str>, &str); 8] = [
        (Some("read propose"), "read propose"),
        (Some("propose read"), "read propose"),
        (Some("propose"), "read propose"),
        (Some(" propose  read "), "read propose"),
        (Some("read"), "read"),
        (Some("read read"), "read"),
        (Some(""), "read"),
        (None, "read"),
    ];
    for (scope, expected) in cases {
        let mut params = Fixture::params(&client);
        params.scope = scope.map(str::to_owned);
        let request = f.oauth.check_request(&params).await.unwrap();
        assert_eq!(request.scope, expected, "{scope:?}");
        let granted = f
            .oauth
            .grant(anna.user.id, anna.passkey_id, &request)
            .await
            .unwrap();
        let saved: String = sqlx::query_scalar("SELECT scope FROM oauth_grant WHERE id = ?")
            .bind(granted.grant.0)
            .fetch_one(f.setup.auth.database().read())
            .await
            .unwrap();
        assert_eq!(saved, expected, "{scope:?}");
    }
}

#[tokio::test]
async fn scope_errors() {
    let f = Fixture::new().await;
    let client = f.client(&[CALLBACK]).await;
    for scope in ["write", "read write", "propose write", "PROPOSE"] {
        let mut params = Fixture::params(&client);
        params.scope = Some(scope.to_owned());
        let Err(RequestError::Redirect(location)) = f.oauth.check_request(&params).await else {
            panic!("{scope}: inget fel till klienten");
        };
        assert_eq!(
            query(&location)[0],
            ("error".to_owned(), "invalid_scope".to_owned()),
            "{scope}"
        );
    }
}

// ---------- O23: ett nytt godkännande ger propose, en refresh token inte ----------

#[tokio::test]
async fn propose_replaces_read() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (first, tokens) = f.tokens(&anna, &client).await;
    assert_eq!(tokens.scope, "read");

    // En refresh token kan inte vidga scope (O16 i spec 004).
    let broader = f
        .oauth
        .refresh(&tokens.refresh_token, &client.id, Some("read propose"))
        .await
        .unwrap_err();
    assert_eq!(broader.code(), "invalid_scope");
    assert_eq!(f.end_reason(first).await, None);

    let mut params = Fixture::params(&client);
    params.scope = Some("propose".to_owned());
    let request = f.oauth.check_request(&params).await.unwrap();
    let granted = f
        .oauth
        .grant(anna.user.id, anna.passkey_id, &request)
        .await
        .unwrap();
    assert_eq!(f.end_reason(first).await.as_deref(), Some("replaced"));
    assert_eq!(f.end_reason(granted.grant).await, None);

    let tokens = f
        .oauth
        .exchange_code(&code_in(&granted.location), &client.id, VERIFIER, None)
        .await
        .unwrap();
    assert_eq!(tokens.scope, "read propose");
    let access = f.oauth.access(&tokens.access_token).await.unwrap().unwrap();
    assert_eq!(access.scope, "read propose");
    let refreshed = f
        .oauth
        .refresh(&tokens.refresh_token, &client.id, None)
        .await
        .unwrap();
    assert_eq!(refreshed.scope, "read propose");
}

// ---------- O12–O14: koder ----------

#[tokio::test]
async fn code_with_pkce() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let other = f.client(&[CALLBACK]).await;
    let (_, code) = f.grant(&anna, &client).await;
    assert_eq!(code.len(), 43);

    let wrong_verifier = f
        .oauth
        .exchange_code(
            &code,
            &client.id,
            "fel-verifier-som-ar-langt-nog-for-att-se-riktigt-ut",
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(wrong_verifier.code(), "invalid_grant");
    let wrong_client = f
        .oauth
        .exchange_code(&code, &other.id, VERIFIER, None)
        .await
        .unwrap_err();
    assert_eq!(wrong_client.code(), "invalid_grant");
    let unknown_client = f
        .oauth
        .exchange_code(&code, "finns-inte", VERIFIER, None)
        .await
        .unwrap_err();
    assert_eq!(unknown_client.code(), "invalid_client");
    let wrong_resource = f
        .oauth
        .exchange_code(
            &code,
            &client.id,
            VERIFIER,
            Some("http://localhost:3000/annan"),
        )
        .await
        .unwrap_err();
    assert_eq!(wrong_resource.code(), "invalid_target");

    let tokens = f
        .oauth
        .exchange_code(
            &code,
            &client.id,
            VERIFIER,
            Some("HTTP://localhost:3000/mcp"),
        )
        .await
        .unwrap();
    assert_eq!(tokens.expires_in, 3600);
    assert_eq!(tokens.scope, "read");
}

#[tokio::test]
async fn code_expires_after_five_minutes() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (_, code) = f.grant(&anna, &client).await;

    f.advance(minutes(5) + SignedDuration::from_secs(1));

    let error = f
        .oauth
        .exchange_code(&code, &client.id, VERIFIER, None)
        .await
        .unwrap_err();
    assert_eq!(error.code(), "invalid_grant");
}

#[tokio::test]
async fn code_reuse_ends_the_grant() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (grant, code) = f.grant(&anna, &client).await;
    let first = f
        .oauth
        .exchange_code(&code, &client.id, VERIFIER, None)
        .await
        .unwrap();

    let again = f
        .oauth
        .exchange_code(&code, &client.id, VERIFIER, None)
        .await
        .unwrap_err();

    assert_eq!(again.code(), "invalid_grant");
    assert_eq!(f.end_reason(grant).await.as_deref(), Some("code_reuse"));
    assert!(f.oauth.access(&first.access_token).await.unwrap().is_none());
    let refresh = f
        .oauth
        .refresh(&first.refresh_token, &client.id, None)
        .await
        .unwrap_err();
    assert_eq!(refresh.code(), "invalid_grant");
}

// ---------- O16 och T4: refresh ----------

#[tokio::test]
async fn refresh_rotates_and_detects_reuse() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (grant, first) = f.tokens(&anna, &client).await;

    let second = f
        .oauth
        .refresh(&first.refresh_token, &client.id, Some("read"))
        .await
        .unwrap();
    assert_ne!(second.refresh_token, first.refresh_token);
    assert!(
        f.oauth
            .access(&second.access_token)
            .await
            .unwrap()
            .is_some()
    );
    // Den gamla access token gäller tills den går ut.
    assert!(f.oauth.access(&first.access_token).await.unwrap().is_some());

    // Rensningen tar inte bort en utbytt refresh token förrän den skulle ha gått ut.
    f.oauth.purge().await.unwrap();
    let reuse = f
        .oauth
        .refresh(&first.refresh_token, &client.id, None)
        .await
        .unwrap_err();

    assert_eq!(reuse.code(), "invalid_grant");
    assert_eq!(f.end_reason(grant).await.as_deref(), Some("refresh_reuse"));
    let after = f
        .oauth
        .refresh(&second.refresh_token, &client.id, None)
        .await
        .unwrap_err();
    assert_eq!(after.code(), "invalid_grant");
    assert!(
        f.oauth
            .access(&second.access_token)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn refresh_scope_and_client() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let other = f.client(&[CALLBACK]).await;
    let (grant, tokens) = f.tokens(&anna, &client).await;

    let broader = f
        .oauth
        .refresh(&tokens.refresh_token, &client.id, Some("read write"))
        .await
        .unwrap_err();
    assert_eq!(broader.code(), "invalid_scope");
    let wrong_client = f
        .oauth
        .refresh(&tokens.refresh_token, &other.id, None)
        .await
        .unwrap_err();
    assert_eq!(wrong_client.code(), "invalid_grant");
    assert_eq!(f.end_reason(grant).await, None);
    // Inget av det förbrukade token.
    f.oauth
        .refresh(&tokens.refresh_token, &client.id, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn refresh_token_lives_thirty_days() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (_, first) = f.tokens(&anna, &client).await;
    let (_, second) = f.tokens(&anna, &f.client(&[CALLBACK]).await).await;
    let _ = second;

    f.advance(SignedDuration::from_hours(30 * 24) - SignedDuration::from_secs(1));
    let refreshed = f
        .oauth
        .refresh(&first.refresh_token, &client.id, None)
        .await;
    assert!(refreshed.is_ok(), "{refreshed:?}");
    let refreshed = refreshed.unwrap();

    f.advance(SignedDuration::from_hours(30 * 24));
    let error = f
        .oauth
        .refresh(&refreshed.refresh_token, &client.id, None)
        .await
        .unwrap_err();
    assert_eq!(error.code(), "invalid_grant");
}

// ---------- T2: bara hashen ----------

#[tokio::test]
async fn only_hashes_are_stored() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (grant, code) = f.grant(&anna, &client).await;
    let _ = grant;
    let tokens = f
        .oauth
        .exchange_code(&code, &client.id, VERIFIER, None)
        .await
        .unwrap();

    for token in [&tokens.access_token, &tokens.refresh_token] {
        assert_eq!(token.len(), 43, "{token}");
        assert!(
            token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "{token}"
        );
    }
    let hashes: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT token_hash FROM oauth_token ORDER BY kind")
            .fetch_all(f.setup.auth.database().read())
            .await
            .unwrap();
    assert_eq!(
        hashes,
        [
            crate::auth::sha256(tokens.access_token.as_bytes()),
            crate::auth::sha256(tokens.refresh_token.as_bytes()),
        ]
    );

    // Ingen kolumn i någon tabell har en token eller koden i klartext.
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )
    .fetch_all(f.setup.auth.database().read())
    .await
    .unwrap();
    for table in tables {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT * FROM {table}")))
            .fetch_all(f.setup.auth.database().read())
            .await
            .unwrap();
        for row in rows {
            for column in 0..row.len() {
                let text: Option<String> = row.try_get(column).ok().flatten();
                let blob: Option<Vec<u8>> = row.try_get(column).ok().flatten();
                let value = text.map(String::into_bytes).or(blob).unwrap_or_default();
                for secret in [&tokens.access_token, &tokens.refresh_token, &code] {
                    assert!(
                        !value.windows(secret.len()).any(|w| w == secret.as_bytes()),
                        "{table} har en token i klartext"
                    );
                }
            }
        }
    }
}

// ---------- T3, T5 och M9: uppslag ----------

#[tokio::test]
async fn lookup_access_token() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let (bo, _) = f.user("Bo Berg", "bo@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (annas_grant, annas) = f.tokens(&anna, &client).await;
    let (bos_grant, bos) = f.tokens(&bo, &client).await;

    let access = f.oauth.access(&annas.access_token).await.unwrap().unwrap();
    assert_eq!((access.user, access.grant), (anna.user.id, annas_grant));
    assert_eq!(access.scope, "read");
    let access = f.oauth.access(&bos.access_token).await.unwrap().unwrap();
    assert_eq!((access.user, access.grant), (bo.user.id, bos_grant));
    assert!(f.oauth.access("okänd").await.unwrap().is_none());
    // En refresh token är ingen access token.
    assert!(
        f.oauth
            .access(&annas.refresh_token)
            .await
            .unwrap()
            .is_none()
    );

    f.advance(SignedDuration::from_mins(60) - SignedDuration::from_secs(1));
    assert!(f.oauth.access(&annas.access_token).await.unwrap().is_some());
    f.advance(SignedDuration::from_secs(1));
    assert!(f.oauth.access(&annas.access_token).await.unwrap().is_none());
}

#[tokio::test]
async fn lookup_rejects_ended_grant_and_other_resource() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (grant, tokens) = f.tokens(&anna, &client).await;

    // Godkännandet upphör, men raderna i oauth_token finns kvar tills rensningen.
    f.execute("UPDATE oauth_grant SET ended_at = '2026-01-01T00:00:00Z', end_reason = 'revoked'")
        .await
        .unwrap();
    assert_eq!(f.setup.count("oauth_token").await, 2);
    assert!(
        f.oauth
            .access(&tokens.access_token)
            .await
            .unwrap()
            .is_none()
    );
    let _ = grant;

    // Samma databas med en annan offentlig adress.
    let (_, other_tokens) = f.tokens(&anna, &client).await;
    let elsewhere = OAuth::new(
        f.setup.auth.clone(),
        &"https://maya.example.se".parse().unwrap(),
    );
    assert!(
        elsewhere
            .access(&other_tokens.access_token)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        f.oauth
            .access(&other_tokens.access_token)
            .await
            .unwrap()
            .is_some()
    );
}

// ---------- T1: en ny tillgång ersätter den förra ----------

#[tokio::test]
async fn replaced_by_a_new_grant() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let (bo, _) = f.user("Bo Berg", "bo@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let other = f.client(&[CALLBACK]).await;
    let (first, _) = f.grant(&anna, &client).await;
    let (annas_other, _) = f.grant(&anna, &other).await;
    let (bos, _) = f.grant(&bo, &client).await;

    let (second, _) = f.grant(&anna, &client).await;

    assert_eq!(f.end_reason(first).await.as_deref(), Some("replaced"));
    assert_eq!(f.end_reason(second).await, None);
    assert_eq!(f.end_reason(annas_other).await, None);
    assert_eq!(f.end_reason(bos).await, None);
    let row = sqlx::query("SELECT passkey_id, created_at FROM oauth_grant WHERE id = ?")
        .bind(second.0)
        .fetch_one(f.setup.auth.database().read())
        .await
        .unwrap();
    assert_eq!(row.get::<i64, _>(0), anna.passkey_id.0);
    let created: String = row.get(1);
    assert!(close(created.parse().unwrap(), f.setup.clock.now()));
}

// ---------- T6: rensningen ----------

#[tokio::test]
async fn purge_tokens_sessions_and_grants() {
    let f = Fixture::new().await;
    let (anna, mut device) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (old_grant, old) = f.tokens(&anna, &client).await;
    let rotated = old.refresh_token.clone();
    let fresh = f.oauth.refresh(&rotated, &client.id, None).await.unwrap();
    // Ett godkännande som upphör: dess tokens raderas.
    let (ended, _) = f.tokens(&anna, &f.client(&[CALLBACK]).await).await;
    f.oauth.disconnect(anna.user.id, ended).await.unwrap();
    // En utgången session.
    f.setup.login(&mut device, false).await.unwrap();

    f.advance(SignedDuration::from_hours(13));
    let purged = f.oauth.purge().await.unwrap();

    assert_eq!(purged.sessions, 1);
    // Två utgångna access tokens och båda för det upphörda godkännandet.
    assert_eq!(purged.tokens, 4, "{purged:?}");
    let left: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT kind, used_at FROM oauth_token ORDER BY used_at IS NULL, kind")
            .fetch_all(f.setup.auth.database().read())
            .await
            .unwrap();
    // Den utbytta refresh token ligger kvar, och den giltiga.
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left[0].1.is_some());
    assert_eq!(f.end_reason(old_grant).await, None);
    let _ = fresh;
}

#[tokio::test]
async fn purge_expires_grants_without_refresh_token() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    // Ett godkännande vars kod aldrig byttes, och ett som just gavs.
    let (unused, _) = f.grant(&anna, &client).await;
    let (_, tokens) = f.tokens(&anna, &f.client(&[CALLBACK]).await).await;
    f.advance(SignedDuration::from_mins(11));
    let (young, _) = f.grant(&anna, &f.client(&[CALLBACK]).await).await;

    let purged = f.oauth.purge().await.unwrap();

    assert_eq!(purged.expired_grants, 1);
    assert_eq!(f.end_reason(unused).await.as_deref(), Some("expired"));
    assert_eq!(f.end_reason(young).await, None);
    assert!(
        f.oauth
            .access(&tokens.access_token)
            .await
            .unwrap()
            .is_some()
    );

    // Efter 30 dagar har även det andra ingen giltig refresh token.
    f.advance(SignedDuration::from_hours(30 * 24));
    assert_eq!(f.oauth.purge().await.unwrap().expired_grants, 2);
}

// ---------- W48 och T1: användaren kopplar från ----------

#[tokio::test]
async fn disconnect_by_the_user() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let (bo, _) = f.user("Bo Berg", "bo@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (annas, tokens) = f.tokens(&anna, &client).await;
    let (bos, _) = f.tokens(&bo, &client).await;
    f.advance(SignedDuration::from_secs(5));
    let (annas_newer, _) = f.grant(&anna, &f.client(&[CALLBACK]).await).await;

    let listed = f.oauth.grants(anna.user.id).await.unwrap();
    assert_eq!(
        listed.iter().map(|g| g.id).collect::<Vec<_>>(),
        [annas_newer, annas]
    );
    assert_eq!(listed[0].client_name.as_deref(), Some("Claude Code"));
    assert_eq!(listed[0].passkey_name.as_deref(), Some("Firefox på Linux"));
    assert_eq!(listed[0].last_used_at, None);

    let error = f.oauth.disconnect(anna.user.id, bos).await.unwrap_err();
    assert!(matches!(error, OAuthError::NotFound), "{error}");
    assert_eq!(f.end_reason(bos).await, None);

    let disconnected = f.oauth.disconnect(anna.user.id, annas).await.unwrap();
    assert_eq!(disconnected.client_name.as_deref(), Some("Claude Code"));
    assert_eq!(f.end_reason(annas).await.as_deref(), Some("revoked"));
    assert!(
        f.oauth
            .access(&tokens.access_token)
            .await
            .unwrap()
            .is_none()
    );
    let refresh = f
        .oauth
        .refresh(&tokens.refresh_token, &client.id, None)
        .await
        .unwrap_err();
    assert_eq!(refresh.code(), "invalid_grant");
    assert_eq!(
        f.oauth
            .grants(anna.user.id)
            .await
            .unwrap()
            .iter()
            .map(|g| g.id)
            .collect::<Vec<_>>(),
        [annas_newer]
    );
    // En andra gång finns det inget som gäller.
    assert!(matches!(
        f.oauth.disconnect(anna.user.id, annas).await,
        Err(OAuthError::NotFound)
    ));
}

// ---------- O17: återkallning ----------

#[tokio::test]
async fn revoke_refresh_and_access_tokens() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let other = f.client(&[CALLBACK]).await;
    let (grant, tokens) = f.tokens(&anna, &client).await;

    // En okänd token och en token som hör till en annan klient ändrar inget.
    f.oauth.revoke("okänd", &client.id).await.unwrap();
    f.oauth
        .revoke(&tokens.refresh_token, &other.id)
        .await
        .unwrap();
    f.oauth
        .revoke(&tokens.access_token, &other.id)
        .await
        .unwrap();
    assert!(
        f.oauth
            .access(&tokens.access_token)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(f.end_reason(grant).await, None);

    // En access token slutar gälla för sig.
    f.oauth
        .revoke(&tokens.access_token, &client.id)
        .await
        .unwrap();
    assert!(
        f.oauth
            .access(&tokens.access_token)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(f.end_reason(grant).await, None);
    let fresh = f
        .oauth
        .refresh(&tokens.refresh_token, &client.id, None)
        .await
        .unwrap();

    // En refresh token gör att godkännandet upphör.
    f.oauth
        .revoke(&fresh.refresh_token, &client.id)
        .await
        .unwrap();
    assert_eq!(f.end_reason(grant).await.as_deref(), Some("client_logout"));
    assert!(f.oauth.access(&fresh.access_token).await.unwrap().is_none());
}

// ---------- D19: senast använd ----------

#[tokio::test]
async fn last_used_at_most_once_a_minute() {
    let f = Fixture::new().await;
    let (anna, _) = f.user("Anna Andersson", "anna@example.se").await;
    let client = f.client(&[CALLBACK]).await;
    let (grant, tokens) = f.tokens(&anna, &client).await;
    let last_used = async || -> Option<String> {
        sqlx::query_scalar("SELECT last_used_at FROM oauth_grant WHERE id = ?")
            .bind(grant.0)
            .fetch_one(f.setup.auth.database().read())
            .await
            .unwrap()
    };
    // Skrivpoolen har en enda connection, så total_changes() räknar varje skrivning.
    let changes = async || -> i64 {
        let mut tx = f.setup.auth.database().begin_write().await.unwrap();
        let changes = sqlx::query_scalar("SELECT total_changes()")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        changes
    };

    f.oauth.access(&tokens.access_token).await.unwrap().unwrap();
    let first = last_used().await.expect("satt vid första uppslaget");
    let writes = changes().await;

    f.advance(SignedDuration::from_secs(59));
    f.oauth.access(&tokens.access_token).await.unwrap().unwrap();
    assert_eq!(last_used().await.as_deref(), Some(first.as_str()));
    assert_eq!(changes().await, writes, "uppslaget skrev till databasen");

    f.advance(SignedDuration::from_secs(1));
    f.oauth.access(&tokens.access_token).await.unwrap().unwrap();
    assert_ne!(last_used().await.as_deref(), Some(first.as_str()));
    assert_eq!(changes().await, writes + 1);
}

#[test]
fn params_from_query_and_back() {
    let query = "response_type=code&client_id=abc&state=a%2Bb%26c%23d%2525&x=1&redirect_uri=http%3A%2F%2Flocalhost%3A5555%2Fcb%3Fy%3D2";
    let params = AuthorizeParams::from_query(query);
    assert_eq!(params.state.as_deref(), Some("a+b&c#d%25"));
    assert_eq!(
        params.redirect_uri.as_deref(),
        Some("http://localhost:5555/cb?y=2")
    );
    assert_eq!(AuthorizeParams::from_query(&params.to_query()), params);
    assert_eq!(AuthorizeParams::from_query(&format!("?{query}")), params);
    // En parameter två gånger gör begäran ogiltig.
    assert_eq!(
        AuthorizeParams::from_query("client_id=abc&client_id=def"),
        AuthorizeParams::default()
    );
}
