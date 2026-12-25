//! OAuth 2.1 för MCP över HTTP: metadata, registrering, godkännande, tokens och grinden (krav Q3).

// `generate_route_list(App)` bygger djupt nästlade typer, som i maya-app.
#![recursion_limit = "256"]

mod common;

use common::{Browser, Server, account, client_with, oauth_grant_for, session};
use reqwest::{StatusCode, header};
use serde_json::{Value, json};
use sqlx::Connection;

/// En lång begäran till `/oauth/authorize` med värden som själva är kodade (risk R7).
fn long_authorize_query() -> String {
    let padding = "x".repeat(1500);
    format!(
        "/oauth/authorize?response_type=code&client_id=abc&state=a%2Bb%26c%23d%2525\
         &redirect_uri=http%3A%2F%2Flocalhost%3A5555%2Fcb%3Fx%3D1%26y%3D2&pad={padding}"
    )
}

#[tokio::test]
async fn gate_keeps_the_whole_query() {
    let server = Server::start();
    let target = long_authorize_query();
    assert!(target.len() > 1500);

    let response = client_with(None)
        .get(server.url(&target))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let location = response.headers()["location"].to_str().unwrap();
    let query = location.strip_prefix("/logga-in?").unwrap();
    let next: Vec<String> = url::form_urlencoded::parse(query.as_bytes())
        .filter(|(key, _)| key == "next")
        .map(|(_, value)| value.into_owned())
        .collect();
    assert_eq!(next, [target]);
}

fn client() -> reqwest::Client {
    client_with(None)
}

fn http() -> reqwest::Client {
    client_with(None)
}

async fn json_of(response: reqwest::Response) -> Value {
    serde_json::from_str(&response.text().await.unwrap()).unwrap()
}

#[tokio::test]
async fn metadata() {
    let server = Server::start();
    let base = server.url("");
    let expected = json!({
        "resource": format!("{base}/mcp"),
        "authorization_servers": [base],
        "scopes_supported": ["read", "propose"],
        "bearer_methods_supported": ["header"],
        "resource_name": "Maya",
    });

    for path in [
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-protected-resource",
    ] {
        let response = client().get(server.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(json_of(response).await, expected, "{path}");
    }

    let response = client()
        .get(server.url("/.well-known/oauth-authorization-server"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_of(response).await,
        json!({
            "issuer": base,
            "authorization_endpoint": format!("{base}/oauth/authorize"),
            "token_endpoint": format!("{base}/oauth/token"),
            "registration_endpoint": format!("{base}/oauth/register"),
            "revocation_endpoint": format!("{base}/oauth/revoke"),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "revocation_endpoint_auth_methods_supported": ["none"],
            "scopes_supported": ["read", "propose"],
            "authorization_response_iss_parameter_supported": true,
        })
    );
}

#[tokio::test]
async fn metadata_with_public_url() {
    let address = format!("127.0.0.1:{}", free_port());
    let _server = Server::start_in(
        tempfile::tempdir().unwrap(),
        &[
            "--listen",
            &address,
            "--public-url",
            "https://maya.example.se/",
        ],
    );
    let metadata = |path: &'static str| {
        let address = address.clone();
        async move {
            let response = client()
                .get(format!("http://{address}{path}"))
                .header(header::HOST, "maya.example.se")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            json_of(response).await
        }
    };

    let resource = metadata("/.well-known/oauth-protected-resource/mcp").await;
    assert_eq!(resource["resource"], "https://maya.example.se/mcp");
    assert_eq!(
        resource["authorization_servers"],
        json!(["https://maya.example.se"])
    );
    let server_metadata = metadata("/.well-known/oauth-authorization-server").await;
    assert_eq!(server_metadata["issuer"], "https://maya.example.se");
    for field in [
        "authorization_endpoint",
        "token_endpoint",
        "registration_endpoint",
        "revocation_endpoint",
    ] {
        assert!(
            server_metadata[field]
                .as_str()
                .unwrap()
                .starts_with("https://maya.example.se/oauth/"),
            "{field}"
        );
    }
}

/// Båda scopes i båda dokumenten, också med `--public-url` (krav O20).
#[tokio::test]
async fn scopes_supported_with_public_url() {
    let address = format!("127.0.0.1:{}", free_port());
    let _server = Server::start_in(
        tempfile::tempdir().unwrap(),
        &[
            "--listen",
            &address,
            "--public-url",
            "https://maya.example.se/",
        ],
    );
    for path in [
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-authorization-server",
    ] {
        let response = client()
            .get(format!("http://{address}{path}"))
            .header(header::HOST, "maya.example.se")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(
            json_of(response).await["scopes_supported"],
            json!(["read", "propose"]),
            "{path}"
        );
    }
}

/// En ledig port på 127.0.0.1.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn register(server: &Server, body: Value) -> reqwest::Response {
    client()
        .post(server.url("/oauth/register"))
        .json(&body)
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn register_a_public_client() {
    let mut server = Server::start();

    let response = register(
        &server,
        json!({
            "client_name": "  Claude\u{202E}  Code ",
            "redirect_uris": ["http://localhost:5555/callback"],
            "client_secret": "hemligt",
            "token_endpoint_auth_method": "client_secret_basic",
            "grant_types": ["client_credentials"],
            "application_type": "native",
        }),
    )
    .await;

    assert_eq!(response.status(), StatusCode::CREATED);
    let body = json_of(response).await;
    let id = body["client_id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 21);
    assert!(body["client_id_issued_at"].as_i64().unwrap() > 1_700_000_000);
    assert_eq!(
        body,
        json!({
            "client_id": id,
            "client_id_issued_at": body["client_id_issued_at"],
            "client_name": "Claude Code",
            "redirect_uris": ["http://localhost:5555/callback"],
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
        })
    );

    // Utan namn, och med en adress som inte godtas.
    let response = register(
        &server,
        json!({ "redirect_uris": ["https://a.example/cb"] }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert!(json_of(response).await.get("client_name").is_none());
    let response = register(
        &server,
        json!({ "redirect_uris": ["http://example.com/cb"] }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["error"], "invalid_redirect_uri");
    let response = register(&server, json!({ "client_name": "x" })).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["error"], "invalid_redirect_uri");
    let response = client()
        .post(server.url("/oauth/register"))
        .header(header::CONTENT_TYPE, "application/json")
        .body("inte json")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["error"], "invalid_client_metadata");

    // 16 KiB och en byte.
    let padding = "x".repeat(16 * 1024);
    let response = register(
        &server,
        json!({ "client_name": padding, "redirect_uris": ["http://localhost/cb"] }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Gränsen i C7: två lyckade ovan, 28 till, och den 31:a nekas.
    for _ in 0..28 {
        let response = register(&server, json!({ "redirect_uris": ["http://localhost/cb"] })).await;
        assert_eq!(response.status(), StatusCode::CREATED);
    }
    let response = register(&server, json!({ "redirect_uris": ["http://localhost/cb"] })).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    server.wait_for_log("registreringen av OAuth-klienter är stängd i en timme");
}

#[tokio::test]
async fn gate_paths() {
    let server = Server::start();
    let open = [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-authorization-server",
    ];
    for path in open {
        let response = client().get(server.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
    for path in ["/oauth/register", "/oauth/token", "/oauth/revoke"] {
        let status = client()
            .post(server.url(path))
            .send()
            .await
            .unwrap()
            .status();
        assert!(
            status != StatusCode::SEE_OTHER && status != StatusCode::UNAUTHORIZED,
            "{path}: {status}"
        );
    }
    // Inte öppna.
    let response = client()
        .get(server.url("/oauth/authorize?client_id=x"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let response = client()
        .post(server.url("/api/oauth/x"))
        .header(header::ORIGIN, server.url(""))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // Med värden 127.0.0.1 omdirigeras inte de öppna vägarna, men /oauth/authorize gör det.
    let port = server.port();
    for path in open {
        let status = client()
            .get(format!("http://127.0.0.1:{port}{path}"))
            .send()
            .await
            .unwrap()
            .status();
        assert_ne!(status, StatusCode::PERMANENT_REDIRECT, "{path}");
    }
    for path in ["/oauth/register", "/oauth/token", "/oauth/revoke"] {
        let status = client()
            .post(format!("http://127.0.0.1:{port}{path}"))
            .send()
            .await
            .unwrap()
            .status();
        assert_ne!(status, StatusCode::PERMANENT_REDIRECT, "{path}");
    }
    let status = client()
        .get(format!("http://127.0.0.1:{port}/oauth/authorize"))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);

    // En främmande Origin stoppas inte på de tre, men på POST /oauth/authorize.
    for path in ["/oauth/register", "/oauth/token", "/oauth/revoke"] {
        let status = client()
            .post(server.url(path))
            .header(header::ORIGIN, "https://example.com")
            .send()
            .await
            .unwrap()
            .status();
        assert_ne!(status, StatusCode::FORBIDDEN, "{path}");
    }
    let status = client()
        .post(server.url("/oauth/authorize"))
        .header(header::ORIGIN, "https://example.com")
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn frame_headers() {
    let server = Server::start();
    let token = session(&server).await;
    let signed_in = client_with(Some(&token));
    let signed_out = client();

    for (client, path) in [
        (&signed_in, "/"),
        (&signed_out, "/logga-in"),
        (&signed_out, "/skapa-konto"),
        (&signed_in, "/konto"),
        (&signed_in, "/finns/inte"),
    ] {
        let response = client.get(server.url(path)).send().await.unwrap();
        let headers = response.headers();
        assert_eq!(
            headers
                .get("content-security-policy")
                .map(|v| v.to_str().unwrap()),
            Some("frame-ancestors 'none'"),
            "{path}"
        );
        assert_eq!(
            headers.get("x-frame-options").map(|v| v.to_str().unwrap()),
            Some("DENY"),
            "{path}"
        );
    }
}

async fn token_request(server: &Server, form: &[(&str, &str)]) -> reqwest::Response {
    client()
        .post(server.url("/oauth/token"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form_body(form))
        .send()
        .await
        .unwrap()
}

fn form_body(form: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish()
}

fn assert_no_store(response: &reqwest::Response) {
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(response.headers()[header::PRAGMA], "no-cache");
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
}

#[tokio::test]
async fn token_errors() {
    let server = Server::start();
    let client_id =
        json_of(register(&server, json!({ "redirect_uris": ["http://localhost/cb"] })).await).await
            ["client_id"]
            .as_str()
            .unwrap()
            .to_owned();

    for (form, error) in [
        (vec![("grant_type", "password")], "unsupported_grant_type"),
        (
            vec![
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code_verifier", "v"),
            ],
            "invalid_request",
        ),
        (
            vec![
                ("grant_type", "authorization_code"),
                ("code", "c"),
                ("client_id", "finns-inte"),
                ("code_verifier", "v"),
            ],
            "invalid_client",
        ),
        (
            vec![
                ("grant_type", "authorization_code"),
                ("code", "okänd"),
                ("client_id", &client_id),
                ("code_verifier", "v"),
            ],
            "invalid_grant",
        ),
        (
            vec![("grant_type", "refresh_token"), ("client_id", &client_id)],
            "invalid_request",
        ),
    ] {
        let response = token_request(&server, &form).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{error}");
        assert_no_store(&response);
        assert_eq!(
            json_of(response).await,
            json!({ "error": error }),
            "{form:?}"
        );
    }

    let response = client()
        .post(server.url("/oauth/token"))
        .json(&json!({ "grant_type": "authorization_code" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_no_store(&response);
    assert_eq!(json_of(response).await["error"], "invalid_request");
}

#[tokio::test]
async fn refresh_and_revoke() {
    let mut server = Server::start();
    session(&server).await;
    let tokens = oauth_grant_for(&server, 1, "read").await;

    let response = token_request(
        &server,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &tokens.refresh),
            ("client_id", &tokens.client_id),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_no_store(&response);
    let body = json_of(response).await;
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 3600);
    assert_eq!(body["scope"], "read");
    let access = body["access_token"].as_str().unwrap().to_owned();
    let refresh = body["refresh_token"].as_str().unwrap().to_owned();
    assert_ne!(refresh, tokens.refresh);
    assert_eq!(access.len(), 43);

    // Den gamla igen: godkännandet upphör, och en varning loggas.
    let response = token_request(
        &server,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &tokens.refresh),
            ("client_id", &tokens.client_id),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["error"], "invalid_grant");
    let line = server.wait_for_log("refresh_reuse");
    assert!(line.contains("WARN"), "{line}");
    assert!(!server.log().contains(&tokens.refresh));

    // Återkallning: en okänd token ger 200, och en refresh token gör att godkännandet upphör.
    let other = oauth_grant_for(&server, 1, "read").await;
    for token in ["okänd", other.refresh.as_str()] {
        let response = client()
            .post(server.url("/oauth/revoke"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form_body(&[
                ("token", token),
                ("client_id", &other.client_id),
            ]))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{token}");
    }
    let response = client()
        .post(server.url("/mcp"))
        .bearer_auth(&other.access)
        .header(header::ACCEPT, "application/json, text/event-stream")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn purge_at_start() {
    let server = Server::start();
    session(&server).await;
    let valid = oauth_grant_for(&server, 1, "read").await;
    let expired = oauth_grant_for(&server, 1, "read").await;
    let ended = oauth_grant_for(&server, 1, "read").await;
    let _ = (valid, expired);
    server
        .sql("UPDATE oauth_token SET expires_at = '2020-01-01T00:00:00Z' WHERE kind = 'access' AND grant_id = (SELECT min(id) + 1 FROM oauth_grant)")
        .await;
    server
        .sql("UPDATE oauth_grant SET ended_at = '2026-12-22T11:00:00Z', end_reason = 'revoked' WHERE id = (SELECT max(id) FROM oauth_grant)")
        .await;
    let _ = ended;
    let data_dir = server.into_data_dir();

    let mut server = Server::start_in(data_dir, &[]);

    let line = server.wait_for_log("utgångna eller upphörda tokens");
    assert!(line.contains("raderade 3"), "{line}");
    assert_eq!(
        common::count(server.data_dir.path(), "oauth_token").await,
        3
    );
}

// ---------- Etapp 4: godkännandet över HTTP ----------

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r7wW1gFWFOEjXk";
const CHALLENGE: &str = "bwWFMyPfdG9qreDhH2lmftFx_dFeLDalzcT1gb_j68g";
const CALLBACK: &str = "http://localhost:5555/callback";

async fn client_id(server: &Server, uris: &[&str]) -> String {
    let response = register(
        server,
        json!({ "client_name": "Claude Code", "redirect_uris": uris }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    json_of(response).await["client_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// En query till `/oauth/authorize` som går igenom, med ändringarna i `changes`. Ett värde
/// som är `None` tas bort.
fn authorize_query(server: &Server, client: &str, changes: &[(&str, Option<&str>)]) -> String {
    let resource = server.url("/mcp");
    let mut pairs: Vec<(&str, Option<&str>)> = vec![
        ("response_type", Some("code")),
        ("client_id", Some(client)),
        ("redirect_uri", Some(CALLBACK)),
        ("state", Some("a+b&c#d%25")),
        ("scope", Some("read")),
        ("resource", Some(&resource)),
        ("code_challenge", Some(CHALLENGE)),
        ("code_challenge_method", Some("S256")),
    ];
    for (key, value) in changes {
        match pairs.iter_mut().find(|(k, _)| k == key) {
            Some(pair) => pair.1 = *value,
            None => pairs.push((key, *value)),
        }
    }
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        if let Some(value) = value {
            query.append_pair(key, value);
        }
    }
    query.finish()
}

fn query_of(location: &str) -> Vec<(String, String)> {
    let url = url::Url::parse(location).unwrap();
    url.query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn param(location: &str, key: &str) -> Option<String> {
    query_of(location)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

async fn get_page(browser: &Browser, path: &str) -> reqwest::Response {
    browser
        .request(reqwest::Method::GET, path)
        .send()
        .await
        .unwrap()
}

async fn exchange(server: &Server, client: &str, code: &str, verifier: &str) -> reqwest::Response {
    token_request(
        server,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", client),
            ("code_verifier", verifier),
        ],
    )
    .await
}

#[tokio::test]
async fn authorize_needs_login() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let path = format!(
        "/oauth/authorize?{}",
        authorize_query(&server, &client, &[])
    );

    let response = client_with(None)
        .get(server.url(&path))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let next: String = url::form_urlencoded::byte_serialize(path.as_bytes()).collect();
    assert_eq!(
        response.headers()[header::LOCATION],
        format!("/logga-in?next={next}")
    );

    let response = get_page(&browser, &path).await;
    assert_eq!(response.status(), StatusCode::OK);
    let html = response.text().await.unwrap();
    assert!(html.contains("Claude Code"), "{html}");
    assert!(html.contains("Ge tillgång med passkey"), "{html}");
}

#[tokio::test]
async fn authorize_error_page() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let one = client_id(&server, &[CALLBACK]).await;
    let two = client_id(
        &server,
        &[
            "https://assistent.example.com/callback",
            "http://127.0.0.1:7777/cb",
        ],
    )
    .await;
    let https = client_id(&server, &["https://assistent.example.com/callback"]).await;

    for (client, changes) in [
        ("V1StGXR8_Z5jdHi6B-myT", vec![]),
        (two.as_str(), vec![("redirect_uri", None)]),
        (
            one.as_str(),
            vec![("redirect_uri", Some("http://localhost:5555/other"))],
        ),
        (
            one.as_str(),
            vec![("redirect_uri", Some("http://evil.example/callback"))],
        ),
        (
            one.as_str(),
            vec![("redirect_uri", Some("http://127.0.0.1:5555/callback"))],
        ),
        (
            https.as_str(),
            vec![(
                "redirect_uri",
                Some("https://assistent.example.com:8443/callback"),
            )],
        ),
    ] {
        let path = format!(
            "/oauth/authorize?{}",
            authorize_query(&server, client, &changes)
        );
        let response = get_page(&browser, &path).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{changes:?}");
        assert!(response.headers().get(header::LOCATION).is_none());
        assert_eq!(
            response.headers()["content-security-policy"],
            "frame-ancestors 'none'"
        );
        assert_eq!(response.headers()["x-frame-options"], "DENY");
        let html = response.text().await.unwrap();
        assert!(
            html.contains("<title>Anslutningen kan inte fortsätta – Maya</title>"),
            "{html}"
        );
        assert!(html.contains("Programmet som skickade dig hit är inte registrerat i Maya, eller adressen det vill ha svaret till stämmer inte. Inget program har fått tillgång. Starta anslutningen på nytt från programmet."), "{html}");
        assert!(
            html.contains(r#"href="/""#) && html.contains("Till Maya"),
            "{html}"
        );
    }

    for changes in [
        vec![("redirect_uri", Some("http://localhost:6666/callback"))],
        vec![("redirect_uri", None)],
    ] {
        let path = format!(
            "/oauth/authorize?{}",
            authorize_query(&server, &one, &changes)
        );
        let response = get_page(&browser, &path).await;
        assert_eq!(response.status(), StatusCode::OK, "{changes:?}");
        assert_eq!(response.headers()["x-frame-options"], "DENY");
    }
}

#[tokio::test]
async fn authorize_errors_go_to_the_client() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let other_resource = server.url("/annat");
    let issuer = server.url("");

    for (changes, error) in [
        (
            vec![("response_type", Some("token"))],
            "unsupported_response_type",
        ),
        (vec![("code_challenge", None)], "invalid_request"),
        (
            vec![("code_challenge_method", Some("plain"))],
            "invalid_request",
        ),
        (vec![("code_challenge_method", None)], "invalid_request"),
        (vec![("scope", Some("write"))], "invalid_scope"),
        (
            vec![("resource", Some(other_resource.as_str()))],
            "invalid_target",
        ),
    ] {
        let path = format!(
            "/oauth/authorize?{}",
            authorize_query(&server, &client, &changes)
        );
        let response = get_page(&browser, &path).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{changes:?}");
        let location = response.headers()[header::LOCATION]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(location.starts_with(CALLBACK), "{location}");
        assert_eq!(
            query_of(&location),
            [
                ("error".to_owned(), error.to_owned()),
                ("state".to_owned(), "a+b&c#d%25".to_owned()),
                ("iss".to_owned(), issuer.clone()),
            ],
            "{changes:?}"
        );
    }

    let upper = format!("HTTP://LOCALHOST:{}/mcp", server.port());
    let path = format!(
        "/oauth/authorize?{}",
        authorize_query(&server, &client, &[("resource", Some(&upper))])
    );
    assert_eq!(get_page(&browser, &path).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn authorize_defaults() {
    let server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let query = authorize_query(&server, &client, &[("resource", None), ("scope", None)]);

    for _ in 0..2 {
        let response = get_page(&browser, &format!("/oauth/authorize?{query}")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            common::count(server.data_dir.path(), "oauth_grant").await,
            0
        );
    }
    browser.grant(&mut device, &query).await.unwrap();
    // En klient som redan har ett godkännande får sidan igen.
    let response = get_page(&browser, &format!("/oauth/authorize?{query}")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        common::count(server.data_dir.path(), "oauth_grant").await,
        1
    );

    let row = grant_row(&server).await;
    assert_eq!(row.0, server.url("/mcp"));
    assert_eq!(row.1, "read");
}

/// Resurs, scope och passkey för det senaste godkännandet.
async fn grant_row(server: &Server) -> (String, String, i64) {
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
    let row: (String, String, i64) = sqlx::query_as(
        "SELECT resource, scope, passkey_id FROM oauth_grant ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    row
}

async fn passkey_row(server: &Server) -> (i64, String, Option<String>) {
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
    let row = sqlx::query_as("SELECT id, data, last_used_at FROM passkey ORDER BY id LIMIT 1")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    row
}

#[tokio::test]
async fn grant_with_passkey() {
    let server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let query = authorize_query(&server, &client, &[]);
    let before = passkey_row(&server).await;

    let started = browser
        .call("/api/oauth/start", json!({ "query": query }))
        .await
        .unwrap();
    let allowed = started["challenge"]["publicKey"]["allowCredentials"]
        .as_array()
        .unwrap();
    assert_eq!(allowed.len(), 1);
    assert_eq!(
        started["challenge"]["publicKey"]["userVerification"],
        "required"
    );
    let credential = device.login(started["challenge"].clone()).await;
    let location = browser
        .call(
            "/api/oauth/finish",
            json!({ "ceremony": started["ceremony"], "credential": credential }),
        )
        .await
        .unwrap();
    let location = location.as_str().unwrap();

    assert!(location.starts_with(&format!("{CALLBACK}?")), "{location}");
    let code = param(location, "code").unwrap();
    assert_eq!(code.len(), 43);
    assert_eq!(param(location, "state").unwrap(), "a+b&c#d%25");
    assert_eq!(param(location, "iss").unwrap(), server.url(""));
    let after = passkey_row(&server).await;
    assert_eq!(grant_row(&server).await.2, before.0);
    assert_ne!(after.1, before.1, "räknaren är inte sparad");
    assert_ne!(after.2, before.2, "senast använd är inte uppdaterad");

    let response = exchange(&server, &client, &code, VERIFIER).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_no_store(&response);
    let body = json_of(response).await;
    for field in [
        "access_token",
        "token_type",
        "expires_in",
        "refresh_token",
        "scope",
    ] {
        assert!(body.get(field).is_some(), "{field}: {body}");
    }
}

#[tokio::test]
async fn grant_state_is_bound_to_the_session() {
    let server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;

    for changes in [
        vec![("client_id", Some("V1StGXR8_Z5jdHi6B-myT"))],
        vec![("redirect_uri", Some("http://localhost:5555/other"))],
        vec![("code_challenge_method", Some("plain"))],
    ] {
        let query = authorize_query(&server, &client, &changes);
        let error = browser
            .call("/api/oauth/start", json!({ "query": query }))
            .await
            .unwrap_err();
        assert_eq!(error.problem, "invalid_request", "{changes:?}");
    }

    // En ceremoni från en annan session.
    let mut other = Browser::new(&server);
    other.login(&mut device, false).await.unwrap();
    let query = authorize_query(&server, &client, &[]);
    let started = browser
        .call("/api/oauth/start", json!({ "query": query }))
        .await
        .unwrap();
    let credential = device.login(started["challenge"].clone()).await;
    let error = other
        .call(
            "/api/oauth/finish",
            json!({ "ceremony": started["ceremony"], "credential": credential }),
        )
        .await
        .unwrap_err();
    assert_eq!(error.problem, "expired");
    assert_eq!(
        common::count(server.data_dir.path(), "oauth_grant").await,
        0
    );

    // Slutet tar begärans värden ur tillståndet. Skickar webbläsaren andra ändå, gäller de inte.
    let started = browser
        .call("/api/oauth/start", json!({ "query": query }))
        .await
        .unwrap();
    let credential = device.login(started["challenge"].clone()).await;
    let other_query = authorize_query(&server, &client, &[("state", Some("annat"))]);
    let location = browser
        .call(
            "/api/oauth/finish",
            json!({
                "ceremony": started["ceremony"],
                "credential": credential,
                "query": other_query,
                "state": "annat",
            }),
        )
        .await
        .unwrap();
    assert_eq!(
        param(location.as_str().unwrap(), "state").unwrap(),
        "a+b&c#d%25"
    );
}

#[tokio::test]
async fn other_users_passkey_is_rejected() {
    let server = Server::start();
    let (mut anna, mut annas) = account(&server, "Anna Andersson", "anna@example.se").await;
    let (_, mut bos) = account(&server, "Bo Berg", "bo@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let query = authorize_query(&server, &client, &[]);

    let started = anna
        .call("/api/oauth/start", json!({ "query": query }))
        .await
        .unwrap();
    // Bos enhet svarar bara på en passkey i listan.
    let mut challenge = started["challenge"].clone();
    challenge["publicKey"]["allowCredentials"] = json!([]);
    let credential = bos.login(challenge).await;
    let error = anna
        .call(
            "/api/oauth/finish",
            json!({ "ceremony": started["ceremony"], "credential": credential }),
        )
        .await
        .unwrap_err();
    assert_eq!(error.problem, "not_users_passkey");
    assert_eq!(
        common::count(server.data_dir.path(), "oauth_grant").await,
        0
    );

    // En kopia med lägre räknare, efter en bekräftelse som har ökat den.
    anna.grant(&mut annas, &query).await.unwrap();
    annas.set_counter(0);
    let error = anna.grant(&mut annas, &query).await.unwrap_err();
    assert_eq!(error.problem, "possibly_copied");
    assert_eq!(
        common::count(server.data_dir.path(), "oauth_grant").await,
        1
    );
}

#[tokio::test]
async fn grant_without_session() {
    // Länkar in maya-app, så att dess server functions finns i `server_fn_paths()`.
    let _ = leptos_axum::generate_route_list(maya_app::App);
    let server = Server::start();
    let paths: Vec<String> = leptos::server_fn::axum::server_fn_paths()
        .map(|(path, _)| path.to_owned())
        .collect();

    for path in ["/api/oauth/start", "/api/oauth/finish"] {
        assert!(paths.iter().any(|known| known == path), "{path}: {paths:?}");
        let response = http()
            .post(server.url(path))
            .header(header::ORIGIN, server.url(""))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
}

async fn cancel_request(browser: &Browser, body: &str) -> reqwest::Response {
    browser
        .request(reqwest::Method::POST, "/oauth/authorize")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body.to_owned())
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn cancel() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let query = authorize_query(&server, &client, &[]);

    let response = cancel_request(&browser, &query).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let location = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(location.starts_with(CALLBACK), "{location}");
    assert_eq!(
        query_of(&location),
        [
            ("error".to_owned(), "access_denied".to_owned()),
            ("state".to_owned(), "a+b&c#d%25".to_owned()),
            ("iss".to_owned(), server.url("")),
        ]
    );

    let foreign = Browser::at(&server.url(""), "https://example.com");
    let mut foreign = foreign;
    foreign.cookie = browser.cookie.clone();
    assert_eq!(
        cancel_request(&foreign, &query).await.status(),
        StatusCode::FORBIDDEN
    );

    let unknown = authorize_query(&server, "V1StGXR8_Z5jdHi6B-myT", &[]);
    let response = cancel_request(&browser, &unknown).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("Anslutningen kan inte fortsätta")
    );

    // Utan session: till inloggningen med samma begäran, som sedan ger sidan.
    let signed_out = Browser::new(&server);
    let response = cancel_request(&signed_out, &query).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let location = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();
    let next = url::form_urlencoded::parse(location.strip_prefix("/logga-in?").unwrap().as_bytes())
        .find(|(key, _)| key == "next")
        .unwrap()
        .1
        .into_owned();
    assert_eq!(next, format!("/oauth/authorize?{query}"));
    let response = get_page(&browser, &next).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("Ge tillgång med passkey")
    );
}

#[tokio::test]
async fn code_for_tokens() {
    let server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let other = client_id(&server, &[CALLBACK]).await;
    let query = authorize_query(&server, &client, &[]);
    let location = browser.grant(&mut device, &query).await.unwrap();
    let code = param(&location, "code").unwrap();

    for (form, error) in [
        (
            vec![(
                "code_verifier",
                "fel-verifier-fel-verifier-fel-verifier-fel",
            )],
            "invalid_grant",
        ),
        (vec![("client_id", other.as_str())], "invalid_grant"),
        (
            vec![("resource", "http://localhost:1/mcp")],
            "invalid_target",
        ),
    ] {
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("client_id", client.as_str()),
            ("code_verifier", VERIFIER),
        ];
        for (key, value) in &form {
            match fields.iter_mut().find(|(k, _)| k == key) {
                Some(field) => field.1 = value,
                None => fields.push((key, value)),
            }
        }
        let response = token_request(&server, &fields).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{form:?}");
        assert_eq!(json_of(response).await["error"], error, "{form:?}");
    }

    // En annan redirect_uri läses inte (O13).
    let response = token_request(
        &server,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", &client),
            ("code_verifier", VERIFIER),
            ("redirect_uri", "http://localhost:9999/annan"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_no_store(&response);
    let body = json_of(response).await;
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 3600);
    assert_eq!(body["scope"], "read");
}

/// Byter en refresh token, med `scope` om det finns.
async fn refresh_request(
    server: &Server,
    client: &str,
    refresh: &str,
    scope: Option<&str>,
) -> reqwest::Response {
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh),
        ("client_id", client),
    ];
    if let Some(scope) = scope {
        form.push(("scope", scope));
    }
    token_request(server, &form).await
}

/// `scope=propose` ger `read propose` hela vägen, och ersätter tillgången med `read` (O21, O23).
#[tokio::test]
async fn authorize_with_propose() {
    let server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let location = browser
        .grant(&mut device, &authorize_query(&server, &client, &[]))
        .await
        .unwrap();
    let code = param(&location, "code").unwrap();
    assert_eq!(
        json_of(exchange(&server, &client, &code, VERIFIER).await).await["scope"],
        "read"
    );
    let first = grant_row_id(&server).await;

    let query = authorize_query(&server, &client, &[("scope", Some("propose"))]);
    let location = browser.grant(&mut device, &query).await.unwrap();
    let code = param(&location, "code").unwrap();
    let response = exchange(&server, &client, &code, VERIFIER).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_of(response).await;
    assert_eq!(body["scope"], "read propose");
    assert_eq!(grant_row(&server).await.1, "read propose");
    assert_eq!(
        end_reason(&server, first).await.as_deref(),
        Some("replaced")
    );

    let response = refresh_request(
        &server,
        &client,
        body["refresh_token"].as_str().unwrap(),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_of(response).await["scope"], "read propose");
}

/// En refresh token från en tillgång med `read` ger inte `propose` (O23 och O16 i spec 004).
#[tokio::test]
async fn refresh_cannot_add_propose() {
    let server = Server::start();
    session(&server).await;
    let tokens = oauth_grant_for(&server, 1, "read").await;
    for scope in ["read propose", "propose"] {
        let response =
            refresh_request(&server, &tokens.client_id, &tokens.refresh, Some(scope)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{scope}");
        assert_eq!(json_of(response).await["error"], "invalid_scope", "{scope}");
    }
    assert_eq!(end_reason(&server, tokens.grant_id).await, None);
}

async fn grant_row_id(server: &Server) -> i64 {
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
    let id = sqlx::query_scalar("SELECT max(id) FROM oauth_grant")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    id
}

#[tokio::test]
async fn code_reuse() {
    let server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let query = authorize_query(&server, &client, &[]);
    let code = param(&browser.grant(&mut device, &query).await.unwrap(), "code").unwrap();

    let first = json_of(exchange(&server, &client, &code, VERIFIER).await).await;
    let response = exchange(&server, &client, &code, VERIFIER).await;
    assert_eq!(json_of(response).await["error"], "invalid_grant");
    let response = token_request(
        &server,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", first["refresh_token"].as_str().unwrap()),
            ("client_id", &client),
        ],
    )
    .await;
    assert_eq!(json_of(response).await["error"], "invalid_grant");
    let response = http()
        .post(server.url("/mcp"))
        .bearer_auth(first["access_token"].as_str().unwrap())
        .header(header::ACCEPT, "application/json, text/event-stream")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // En kod från innan servern startades om.
    let code = param(&browser.grant(&mut device, &query).await.unwrap(), "code").unwrap();
    let port = server.port();
    let data_dir = server.into_data_dir();
    let server = Server::start_in(data_dir, &["--listen", &format!("127.0.0.1:{port}")]);
    let response = exchange(&server, &client, &code, VERIFIER).await;
    assert_eq!(json_of(response).await["error"], "invalid_grant");
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
    let ended: Vec<String> =
        sqlx::query_scalar("SELECT end_reason FROM oauth_grant WHERE ended_at IS NOT NULL")
            .fetch_all(&mut conn)
            .await
            .unwrap();
    conn.close().await.unwrap();
    // Det andra godkännandet ersatte det första, som redan hade upphört efter återanvändningen.
    assert_eq!(ended, ["code_reuse"]);
}

#[tokio::test]
async fn grants_are_logged() {
    let mut server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let query = authorize_query(&server, &client, &[]);

    // Ett nytt godkännande, och ett till som ersätter det.
    let first = param(&browser.grant(&mut device, &query).await.unwrap(), "code").unwrap();
    let line = server.wait_for_log("nytt OAuth-godkännande");
    for field in [
        "user_id=1",
        "grant_id=1",
        &format!("client_id=\"{client}\""),
    ] {
        assert!(line.contains(field), "{field}: {line}");
    }
    let second = param(&browser.grant(&mut device, &query).await.unwrap(), "code").unwrap();
    server.wait_for_log(r#"reason="replaced""#);
    // code_reuse
    let tokens = json_of(exchange(&server, &client, &second, VERIFIER).await).await;
    exchange(&server, &client, &second, VERIFIER).await;
    server.wait_for_log(r#"reason="code_reuse""#);
    // refresh_reuse
    let third = param(&browser.grant(&mut device, &query).await.unwrap(), "code").unwrap();
    let third = json_of(exchange(&server, &client, &third, VERIFIER).await).await;
    let refresh = [
        ("grant_type", "refresh_token"),
        ("refresh_token", third["refresh_token"].as_str().unwrap()),
        ("client_id", client.as_str()),
    ];
    token_request(&server, &refresh).await;
    token_request(&server, &refresh).await;
    server.wait_for_log(r#"reason="refresh_reuse""#);
    // client_logout
    let fourth = param(&browser.grant(&mut device, &query).await.unwrap(), "code").unwrap();
    let fourth = json_of(exchange(&server, &client, &fourth, VERIFIER).await).await;
    http()
        .post(server.url("/oauth/revoke"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form_body(&[
            ("token", fourth["refresh_token"].as_str().unwrap()),
            ("client_id", &client),
        ]))
        .send()
        .await
        .unwrap();
    let line = server.wait_for_log(r#"reason="client_logout""#);
    for field in ["user_id=1", "grant_id=", &format!("client_id=\"{client}\"")] {
        assert!(line.contains(field), "{field}: {line}");
    }

    let log = server.log();
    for secret in [
        first.as_str(),
        second.as_str(),
        VERIFIER,
        CHALLENGE,
        tokens["access_token"].as_str().unwrap(),
        tokens["refresh_token"].as_str().unwrap(),
        third["refresh_token"].as_str().unwrap(),
        fourth["access_token"].as_str().unwrap(),
    ] {
        assert!(!log.contains(secret), "{secret} står i loggen");
    }
}

#[tokio::test]
async fn rmcp_oauth_client() {
    use rmcp::{
        ServiceExt,
        model::CallToolRequestParams,
        transport::{
            StreamableHttpClientTransport,
            auth::{AuthClient, AuthorizationRequest, OAuthState},
            streamable_http_client::StreamableHttpClientTransportConfig,
        },
    };

    let server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    let mcp = server.url("/mcp");

    // Utan token: 401 med headern som klienten börjar från.
    let response = http()
        .post(&mcp)
        .header(header::ACCEPT, "application/json, text/event-stream")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let challenge = response.headers()[header::WWW_AUTHENTICATE]
        .to_str()
        .unwrap()
        .to_owned();

    let mut state = OAuthState::new(&mcp, None).await.unwrap();
    state
        .start_authorization(
            AuthorizationRequest::new(CALLBACK)
                .with_client_name("rmcp i testet")
                .with_challenge(challenge),
        )
        .await
        .unwrap();
    let authorize_url = state.get_authorization_url().await.unwrap();
    let authorize = url::Url::parse(&authorize_url).unwrap();
    assert_eq!(
        authorize.as_str().split('?').next().unwrap(),
        server.url("/oauth/authorize")
    );
    let query = authorize.query().unwrap().to_owned();
    assert_eq!(
        get_page(&browser, &format!("/oauth/authorize?{query}"))
            .await
            .status(),
        StatusCode::OK
    );
    let location = browser.grant(&mut device, &query).await.unwrap();
    state.handle_callback_url(&location).await.unwrap();
    let manager = state
        .into_authorization_manager()
        .expect("klienten är inloggad");
    let old_token = manager.get_access_token().await.unwrap();

    let auth_client = AuthClient::new(reqwest::Client::new(), manager);
    let manager = auth_client.auth_manager.clone();
    let transport = StreamableHttpClientTransport::with_client(
        auth_client,
        StreamableHttpClientTransportConfig::with_uri(mcp.clone()),
    );
    let mcp_client = ().serve(transport).await.unwrap();
    let result = mcp_client
        .call_tool(CallToolRequestParams::new("list_organisations"))
        .await
        .unwrap();
    assert_eq!(
        result.content[0].as_text().unwrap().text,
        format!(
            "Du har inga företag i Maya än. Registrera ett på {}/foretag.",
            server.url("")
        )
    );

    manager.lock().await.refresh_token().await.unwrap();
    let new_token = manager.lock().await.get_access_token().await.unwrap();
    assert_ne!(new_token, old_token);
    for token in [&new_token, &old_token] {
        let response = http()
            .post(&mcp)
            .bearer_auth(token)
            .header(header::ACCEPT, "application/json, text/event-stream")
            .json(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "protocolVersion": "2025-06-18", "capabilities": {},
                            "clientInfo": { "name": "test", "version": "0" } }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
}

// Etapp 5: sidornas HTML.

/// Taggen som `marker` står i.
fn tag<'a>(html: &'a str, marker: &str) -> &'a str {
    let at = html
        .find(marker)
        .unwrap_or_else(|| panic!("{marker} finns inte:\n{html}"));
    let start = html[..=at].rfind('<').unwrap();
    let end = at + html[at..].find('>').unwrap();
    &html[start..=end]
}

/// Var `marker` står, och att den står där.
fn position(html: &str, marker: &str) -> usize {
    html.find(marker)
        .unwrap_or_else(|| panic!("{marker} finns inte:\n{html}"))
}

/// Registrerar en klient med `body` och svarar med dess id och första adress.
async fn registered(server: &Server, body: Value) -> (String, String) {
    let response = register(server, body).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let json = json_of(response).await;
    (
        json["client_id"].as_str().unwrap().to_owned(),
        json["redirect_uris"][0].as_str().unwrap().to_owned(),
    )
}

/// Sidan "Ge tillgång" för en klient med `name` och `uri`.
async fn grant_page(server: &Server, browser: &Browser, name: Option<&str>, uri: &str) -> String {
    let mut body = json!({ "redirect_uris": [uri] });
    if let Some(name) = name {
        body["client_name"] = json!(name);
    }
    let (client, uri) = registered(server, body).await;
    let query = authorize_query(server, &client, &[("redirect_uri", Some(&uri))]);
    let response = get_page(browser, &format!("/oauth/authorize?{query}")).await;
    assert_eq!(response.status(), StatusCode::OK);
    response.text().await.unwrap()
}

const LEAD: &str = "Programmet kan läsa alla dina företag i Maya, även dem du registrerar senare, och Mayas systemstatus. Det kan inte ändra något. Det programmet läser lämnar Maya och kan skickas till AI-tjänsten som programmet använder.";
const GENERIC: &str = "Ge ett program tillgång till Maya?";

#[tokio::test]
async fn authorize_page_html() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;

    let html = grant_page(&server, &browser, Some("Claude Code"), CALLBACK).await;
    assert!(html.contains("<title>Ge tillgång – Maya</title>"), "{html}");
    assert!(html.contains("m-ledger-lines"), "{html}");
    assert!(tag(&html, "m-card--form").contains("m-card m-card--form"));
    // Toppmenyn har bara ordmärket, fast användaren är inloggad (W19 i spec 002).
    assert!(html.contains("m-wordmark"), "{html}");
    assert!(!html.contains("m-nav__links"), "{html}");
    assert!(!html.contains("Logga ut"), "{html}");
    let heading = position(&html, "Ge Claude Code tillgång till Maya?");
    assert!(position(&html, "m-rule-double") > heading);
    assert!(position(&html, LEAD) > heading);
    let list = position(&html, "<dl");
    assert!(list > position(&html, LEAD));
    let user = position(&html, "Inloggad som");
    let program = position(&html, "<dt>Program</dt>");
    let recipient = position(&html, "Svaret skickas till");
    assert!(
        list < user && user < program && program < recipient,
        "{html}"
    );
    assert!(html[user..program].contains("Anna Andersson"));
    assert!(html[user..program].contains("anna@example.se"));
    assert!(html[program..recipient].contains("Claude Code"));
    assert!(html[program..recipient].contains("Namnet anges av programmet självt."));
    assert!(html.contains("</dl>"));

    let primary = position(
        &html,
        "m-button m-button--lg m-button--primary m-button--block",
    );
    let give = position(&html, "Ge tillgång med passkey");
    let button = &html[primary..give];
    assert!(button.contains("<svg"), "{button}");
    assert!(
        button.contains("M12 10a2 2 0 0 0-2 2c0 1.02-.1 2.51-.26 4"),
        "ikonen fingerprint-pattern: {button}"
    );
    assert!(
        tag(button, "<svg").contains("aria-hidden=\"true\""),
        "{button}"
    );
    let cancel = tag(
        &html,
        "m-button m-button--md m-button--ghost m-button--block",
    );
    assert!(cancel.starts_with("<button"), "{cancel}");
    assert!(position(&html, "Avbryt") > give);
    assert!(!html.contains("autofocus"), "{html}");

    // Regeln för långa namn (W42): högst 40 tecken i rubriken.
    let forty = "Bokföringsassistenten för små företag 40";
    assert_eq!(forty.chars().count(), 40);
    let html = grant_page(&server, &browser, Some(forty), CALLBACK).await;
    assert!(
        html.contains(&format!("Ge {forty} tillgång till Maya?")),
        "{html}"
    );
    assert!(!html.contains(GENERIC));

    let forty_one = "Bokföringsassistenten för små företag 41!";
    assert_eq!(forty_one.chars().count(), 41);
    let html = grant_page(&server, &browser, Some(forty_one), CALLBACK).await;
    assert!(html.contains(GENERIC), "{html}");
    assert!(!html.contains(&format!("Ge {forty_one}")));
    let program = position(&html, "<dt>Program</dt>");
    assert!(
        html[program..].contains(forty_one),
        "hela namnet under Program"
    );

    let html = grant_page(&server, &browser, None, CALLBACK).await;
    assert!(html.contains(GENERIC), "{html}");
    assert!(
        html.contains("Programmet har inte uppgett något namn."),
        "{html}"
    );
    assert!(!html.contains("Namnet anges av programmet självt."));
}

const LEAD_PROPOSE: &str = "Programmet kan läsa alla dina företag i Maya, även dem du registrerar senare, och Mayas systemstatus. Det kan också föreslå ändringar, som du godkänner eller avvisar i Maya. I den här versionen gäller det kontoplanen och leverantörerna. Det kan inte själv ändra något. Det programmet läser lämnar Maya och kan skickas till AI-tjänsten som programmet använder.";
const ALREADY_READS: &str =
    "Programmet har redan tillgång att läsa. Nu ber det om att också få föreslå ändringar.";

/// Ingressen på sidan "Ge tillgång" för `client` med `scope`.
async fn lead_for(server: &Server, browser: &Browser, client: &str, scope: &str) -> String {
    let query = authorize_query(server, client, &[("scope", Some(scope))]);
    let response = get_page(browser, &format!("/oauth/authorize?{query}")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let html = response.text().await.unwrap();
    let marker = "class=\"app-auth__lead\">";
    let start = position(&html, marker) + marker.len();
    let end = start + html[start..].find("</p>").unwrap();
    html[start..end].to_owned()
}

/// Ett godkännande för `user` och `client` med `scope` direkt i databasen, upphört om `ended`.
async fn grant_in_db(server: &Server, user: i64, client: &str, scope: &str, ended: bool) {
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
    let ended_at = ended.then_some("2026-12-22T09:30:00Z");
    sqlx::query(
        "INSERT INTO oauth_grant (user_id, client_id, scope, resource, passkey_id, created_at,
                                  ended_at, end_reason)
         VALUES (?, ?, ?, ?, (SELECT id FROM passkey WHERE user_id = ? LIMIT 1),
                 '2026-12-22T09:00:00Z', ?, CASE WHEN ? IS NULL THEN NULL ELSE 'revoked' END)",
    )
    .bind(user)
    .bind(client)
    .bind(scope)
    .bind(server.url("/mcp"))
    .bind(user)
    .bind(ended_at)
    .bind(ended_at)
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
}

/// Ingressen följer begärans scope och en tidigare tillgång med bara `read` (krav W82).
#[tokio::test]
async fn authorize_page_propose() {
    let server = Server::start();
    let (anna, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let (_bo, _) = account(&server, "Bo Berg", "bo@example.se").await;
    let already = format!("{ALREADY_READS} {LEAD_PROPOSE}");

    let client = client_id(&server, &[CALLBACK]).await;
    assert_eq!(lead_for(&server, &anna, &client, "read").await, LEAD);
    assert_eq!(
        lead_for(&server, &anna, &client, "read propose").await,
        LEAD_PROPOSE
    );
    assert_eq!(
        lead_for(&server, &anna, &client, "propose").await,
        LEAD_PROPOSE
    );

    // En tillgång med bara read för samma klient.
    grant_in_db(&server, 1, &client, "read", false).await;
    assert_eq!(
        lead_for(&server, &anna, &client, "read propose").await,
        already
    );
    assert_eq!(lead_for(&server, &anna, &client, "read").await, LEAD);

    // En tillgång för en annan klient.
    let other = client_id(&server, &[CALLBACK]).await;
    assert_eq!(
        lead_for(&server, &anna, &other, "read propose").await,
        LEAD_PROPOSE
    );

    // En tillgång med read som har upphört.
    let ended = client_id(&server, &[CALLBACK]).await;
    grant_in_db(&server, 1, &ended, "read", true).await;
    assert_eq!(
        lead_for(&server, &anna, &ended, "read propose").await,
        LEAD_PROPOSE
    );

    // En annan användares tillgång för samma klient.
    let bos = client_id(&server, &[CALLBACK]).await;
    grant_in_db(&server, 2, &bos, "read", false).await;
    assert_eq!(
        lead_for(&server, &anna, &bos, "read propose").await,
        LEAD_PROPOSE
    );

    // En tillgång som redan har propose.
    let proposing = client_id(&server, &[CALLBACK]).await;
    grant_in_db(&server, 1, &proposing, "read propose", false).await;
    assert_eq!(
        lead_for(&server, &anna, &proposing, "read propose").await,
        LEAD_PROPOSE
    );
}

const LOOPBACK_NOTICE: &str = "Programmet körs på den här datorn. Ge bara tillgång om du själv just bad det ansluta till Maya.";

#[tokio::test]
async fn authorize_page_notices() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;

    let html = grant_page(&server, &browser, Some("Claude Code"), CALLBACK).await;
    let recipient = position(&html, "Svaret skickas till");
    assert!(
        html[recipient..].contains("Den här datorn (localhost)"),
        "{html}"
    );
    let notice = position(&html, LOOPBACK_NOTICE);
    assert!(tag(&html[..notice], "m-notice").contains("class=\"m-notice\""));
    assert!(notice < position(&html, "Ge tillgång med passkey"));
    assert!(!html.contains("Programmet tar emot svaret på"));

    let html = grant_page(
        &server,
        &browser,
        Some("Assistenten"),
        "https://assistent.example.com/callback",
    )
    .await;
    let recipient = position(&html, "Svaret skickas till");
    assert!(
        html[recipient..].contains("<dd class=\"app-break\">assistent.example.com</dd>"),
        "{html}"
    );
    let text = "Programmet tar emot svaret på assistent.example.com. Ge bara tillgång om du känner igen adressen och själv just bad programmet ansluta till Maya.";
    let notice = position(&html, text);
    assert!(notice < position(&html, "Ge tillgång med passkey"));
    assert!(!html.contains(LOOPBACK_NOTICE));
    assert!(!html.contains("Den här datorn (localhost)"));

    // Lånade tecken skrivs i ASCII-form (W51).
    let html = grant_page(&server, &browser, Some("Exempel"), "https://exämple.se/cb").await;
    assert!(
        html.contains("Programmet tar emot svaret på xn--exmple-cua.se."),
        "{html}"
    );
    let recipient = position(&html, "Svaret skickas till");
    assert!(
        html[recipient..].contains("<dd class=\"app-break\">xn--exmple-cua.se</dd>"),
        "{html}"
    );
    // Den skrivna adressen står bara i det dolda fältet för "Avbryt", tecken för tecken (O19).
    assert_eq!(
        html.matches("exämple").count(),
        2,
        "fältet och sidans data: {html}"
    );
    assert!(tag(&html, "exämple").contains("type=\"hidden\""));
}

#[tokio::test]
async fn authorize_page_without_js() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let html = grant_page(&server, &browser, Some("Claude Code"), CALLBACK).await;

    let hint = "Tillgången gäller tills du kopplar från programmet på sidan Konto, eller efter 30 dagar utan användning.";
    let at = position(&html, hint);
    assert!(
        at > position(&html, ">Avbryt<"),
        "hjälptexten står under knapparna"
    );
    assert!(tag(&html[..at], "m-field__hint").contains("m-field__hint"));
    assert!(
        html.contains(
            "Passkeys kräver JavaScript. Slå på JavaScript för den här sidan och ladda om."
        )
    );
    let primary = tag(&html, "m-button m-button--lg m-button--primary");
    assert!(primary.contains("disabled"), "{primary}");
    let cancel = tag(
        &html,
        "m-button m-button--md m-button--ghost m-button--block",
    );
    assert!(!cancel.contains("disabled"), "{cancel}");
    assert!(cancel.contains("type=\"submit\""), "{cancel}");
    let form = tag(&html, "action=\"/oauth/authorize\"");
    assert!(form.contains("method=\"post\""), "{form}");
    assert!(position(&html, "action=\"/oauth/authorize\"") < position(&html, ">Avbryt<"));
}

#[tokio::test]
async fn login_notice_for_a_program() {
    let server = Server::start();
    account(&server, "Anna Andersson", "anna@example.se").await;
    let text = "Ett program vill ansluta till Maya. Logga in för att se vilket och välja om det ska få tillgång.";
    let page = async |query: &str| {
        let response = client_with(None)
            .get(server.url(&format!("/logga-in?{query}")))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        response.text().await.unwrap()
    };

    let html = page("next=%2Foauth%2Fauthorize%3Fclient_id%3Dx").await;
    let at = position(&html, text);
    assert!(tag(&html[..at], "m-notice").contains("class=\"m-notice\""));
    assert!(at < position(&html, "Håll mig inloggad på den här enheten"));

    let html = page("next=%2Fkonto").await;
    assert!(!html.contains(text), "{html}");
}

#[tokio::test]
async fn switch_account() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let client = client_id(&server, &[CALLBACK]).await;
    let query = authorize_query(&server, &client, &[]);
    let path = format!("/oauth/authorize?{query}");
    let html = get_page(&browser, &path).await.text().await.unwrap();

    // "Byt konto" vid Inloggad som, i ett formulär till utloggningen med begäran i `next`.
    let user = position(&html, "Inloggad som");
    let switch = position(&html, "Byt konto");
    assert!(user < switch && switch < position(&html, "<dt>Program</dt>"));
    let button = tag(&html[..switch], "<button");
    assert!(button.contains("m-button--ghost"), "{button}");
    let form = tag(&html[..switch], "<form");
    assert!(form.contains("action=\"/api/logout\""), "{form}");
    assert!(form.contains("method=\"post\""), "{form}");
    let hidden = tag(&html[..switch], "name=\"next\"");
    let escaped = path.replace('&', "&amp;");
    assert!(hidden.contains(&format!("value=\"{escaped}\"")), "{hidden}");

    let response = browser
        .request(reqwest::Method::POST, "/api/logout")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form_body(&[("next", &path)]))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let next: String = url::form_urlencoded::byte_serialize(path.as_bytes()).collect();
    assert_eq!(
        response.headers()[header::LOCATION],
        format!("/logga-in?next={next}")
    );
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("Max-Age=0"), "{cookie}");
    assert_eq!(common::count(server.data_dir.path(), "session").await, 0);
    let response = get_page(&browser, &path).await;
    assert_eq!(
        response.status(),
        StatusCode::SEE_OTHER,
        "sessionen är raderad"
    );

    // "Logga ut" i toppmenyn leder fortfarande till /logga-in?utloggad.
    let (browser, _) = account(&server, "Bo Berg", "bo@example.se").await;
    let response = browser
        .request(reqwest::Method::POST, "/api/logout")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/logga-in?utloggad");
}

/// Ett godkännande för `user` med en klient som heter `name`, direkt i databasen.
async fn insert_grant(
    server: &Server,
    user: i64,
    name: Option<&str>,
    passkey: Option<i64>,
    times: (&str, Option<&str>, Option<&str>),
) -> i64 {
    insert_grant_with_scope(server, user, name, passkey, times, "read").await
}

/// Som `insert_grant`, med godkännandets scope.
async fn insert_grant_with_scope(
    server: &Server,
    user: i64,
    name: Option<&str>,
    passkey: Option<i64>,
    times: (&str, Option<&str>, Option<&str>),
    scope: &str,
) -> i64 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let client = format!("kortklient{:011}", NEXT.fetch_add(1, Ordering::Relaxed));
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
    sqlx::query(
        "INSERT INTO oauth_client (id, name, redirect_uris, created_at)
         VALUES (?, ?, '[\"http://localhost:5555/callback\"]', '2026-12-01T10:00:00Z')",
    )
    .bind(&client)
    .bind(name)
    .execute(&mut conn)
    .await
    .unwrap();
    let passkey = match passkey {
        Some(id) => id,
        None => sqlx::query_scalar("SELECT id FROM passkey WHERE user_id = ? LIMIT 1")
            .bind(user)
            .fetch_one(&mut conn)
            .await
            .unwrap(),
    };
    let (created, used, ended) = times;
    let id = sqlx::query_scalar(
        "INSERT INTO oauth_grant
             (user_id, client_id, scope, resource, passkey_id, created_at, last_used_at,
              ended_at, end_reason)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, CASE WHEN ? IS NULL THEN NULL ELSE 'revoked' END)
         RETURNING id",
    )
    .bind(user)
    .bind(&client)
    .bind(scope)
    .bind(server.url("/mcp"))
    .bind(passkey)
    .bind(created)
    .bind(used)
    .bind(ended)
    .bind(ended)
    .fetch_one(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    id
}

async fn end_reason(server: &Server, grant: i64) -> Option<String> {
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
    let reason = sqlx::query_scalar("SELECT end_reason FROM oauth_grant WHERE id = ?")
        .bind(grant)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    reason
}

#[tokio::test]
async fn ai_clients_card() {
    let mut server = Server::start();
    let (mut anna, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let (mut bo, _) = account(&server, "Bo Berg", "bo@example.se").await;
    let foot = format!(
        "Lägg till Maya i en AI-klient med adressen <code>{}</code>. Programmet öppnar sedan sidan där du ger tillgång.",
        server.url("/mcp")
    );

    // Utan godkännanden.
    let html = get_page(&bo, "/konto").await.text().await.unwrap();
    let card = position(&html, "id=\"ai-clients-heading\"");
    assert!(
        card > position(&html, "id=\"passkeys-heading\""),
        "under Passkeys"
    );
    assert!(
        html[card..].contains("Inga AI-klienter har tillgång."),
        "{html}"
    );
    assert!(!html[card..].contains("<table"), "{html}");
    assert!(html[card..].contains(&foot), "{html}");

    let passkey_name: String = {
        let url = format!(
            "sqlite://{}",
            server.data_dir.path().join("maya.db").display()
        );
        let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
        let name = sqlx::query_scalar("SELECT name FROM passkey WHERE user_id = 1")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
        name
    };
    let claude = insert_grant(
        &server,
        1,
        Some("Claude Code"),
        None,
        ("2026-12-21T13:32:00Z", Some("2026-12-22T08:05:00Z"), None),
    )
    .await;
    let unnamed = insert_grant(&server, 1, None, None, ("2026-12-22T08:41:00Z", None, None)).await;
    let removed_passkey = insert_grant(
        &server,
        1,
        Some("Assistenten"),
        Some(999),
        ("2026-12-20T07:00:00Z", None, None),
    )
    .await;
    insert_grant(
        &server,
        1,
        Some("Gammal klient"),
        None,
        ("2026-12-22T09:00:00Z", None, Some("2026-12-22T09:30:00Z")),
    )
    .await;

    let html = get_page(&anna, "/konto").await.text().await.unwrap();
    let card = position(&html, "id=\"ai-clients-heading\"");
    assert!(
        card > position(&html, "id=\"passkeys-heading\""),
        "under Passkeys"
    );
    let section = tag(&html[..card], "aria-labelledby=\"ai-clients-heading\"");
    assert!(section.contains("m-card m-card--flush"), "{section}");
    let heading = tag(&html, "id=\"ai-clients-heading\"");
    assert!(heading.contains("tabindex=\"-1\""), "{heading}");
    let html = &html[card..];
    let table = tag(html, "<table");
    assert!(table.contains("m-table m-table--stack"), "{table}");
    assert!(
        table.contains("aria-labelledby=\"ai-clients-heading\""),
        "{table}"
    );
    for column in [">Program<", ">Tillgång sedan<", ">Senast använd<"] {
        assert!(html.contains(column), "{column}");
    }
    assert!(!html.contains("Gammal klient"), "upphörda syns inte");
    assert!(!html.contains("Inga AI-klienter har tillgång."));

    // Nyast först.
    let first = position(html, "Namnlöst program");
    let second = position(html, ">Claude Code<");
    let third = position(html, ">Assistenten<");
    assert!(first < second && second < third, "{html}");
    let row = &html[second..third];
    let th = html[..second].rfind("<th").unwrap();
    assert!(tag(&html[th..], "<th").contains("scope=\"row\""));
    assert!(
        row.contains(&format!(
            "Kan läsa, inte ändra. Fick tillgång med passkeyn {passkey_name}."
        )),
        "{row}"
    );
    assert!(
        row.contains("<span class=\"m-num\">2026-12-21 14:32</span>"),
        "{row}"
    );
    assert!(
        row.contains("<span class=\"m-num\">2026-12-22 09:05</span>"),
        "{row}"
    );
    let button = tag(row, "aria-label=\"Koppla från Claude Code\"");
    assert!(button.contains("m-button m-button--secondary"), "{button}");
    assert!(button.contains("disabled"), "{button}");
    assert!(html[first..second].contains("Inte använd än"));
    assert!(html[first..second].contains("aria-label=\"Koppla från Namnlöst program\""));
    let last = &html[third..];
    assert!(
        last.contains("Kan läsa, inte ändra.<"),
        "utan passkeyns namn: {last}"
    );
    assert!(!last.contains("Fick tillgång med passkeyn"), "{last}");
    assert!(html.contains(&foot), "{html}");

    // Listan som server function.
    let listed = anna.call("/api/oauth/grants", json!({})).await.unwrap();
    let ids: Vec<i64> = listed["grants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|grant| grant["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [unnamed, claude, removed_passkey]);

    // Koppla från: en annan användares godkännande går inte.
    let error = bo
        .call("/api/oauth/disconnect", json!({ "id": claude }))
        .await
        .unwrap_err();
    assert_eq!(error.problem, "failed");
    assert_eq!(end_reason(&server, claude).await, None);

    let name = anna
        .call("/api/oauth/disconnect", json!({ "id": claude }))
        .await
        .unwrap();
    assert_eq!(name, "Claude Code");
    assert_eq!(
        end_reason(&server, claude).await.as_deref(),
        Some("revoked")
    );
    let line = server.wait_for_log(r#"reason="revoked""#);
    assert!(line.contains(&format!("grant_id={claude}")), "{line}");
    assert!(line.contains("user_id=1"), "{line}");
    let html = get_page(&anna, "/konto").await.text().await.unwrap();
    assert!(!html.contains(">Claude Code<"), "{html}");

    // Ett program utan namn svarar med `null`.
    let name = anna
        .call("/api/oauth/disconnect", json!({ "id": unnamed }))
        .await
        .unwrap();
    assert_eq!(name, Value::Null);
}

/// Kommentaren i kortet "AI-klienter" för en tillgång med `propose` (krav W83). Dialogen
/// "Koppla från" renderas i webbläsaren och prövas i A10 i `tests/browser/oauth.test.mjs`.
#[tokio::test]
async fn ai_clients_card_propose() {
    let server = Server::start();
    let (anna, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let passkey_name: String = {
        let url = format!(
            "sqlite://{}",
            server.data_dir.path().join("maya.db").display()
        );
        let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
        let name = sqlx::query_scalar("SELECT name FROM passkey WHERE user_id = 1")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
        name
    };
    insert_grant_with_scope(
        &server,
        1,
        Some("Claude Code"),
        None,
        ("2026-12-21T13:32:00Z", None, None),
        "read propose",
    )
    .await;
    insert_grant_with_scope(
        &server,
        1,
        Some("Assistenten"),
        Some(999),
        ("2026-12-20T07:00:00Z", None, None),
        "read propose",
    )
    .await;
    insert_grant(
        &server,
        1,
        Some("Läsaren"),
        None,
        ("2026-12-19T07:00:00Z", None, None),
    )
    .await;

    let html = get_page(&anna, "/konto").await.text().await.unwrap();
    let html = &html[position(&html, "id=\"ai-clients-heading\"")..];
    let claude = position(html, ">Claude Code<");
    let assistant = position(html, ">Assistenten<");
    let reader = position(html, ">Läsaren<");
    assert!(claude < assistant && assistant < reader, "{html}");
    assert!(
        html[claude..assistant].contains(&format!(
            "Kan läsa och föreslå ändringar. Fick tillgång med passkeyn {passkey_name}."
        )),
        "{html}"
    );
    let removed = &html[assistant..reader];
    assert!(
        removed.contains("Kan läsa och föreslå ändringar.<"),
        "utan passkeyns namn: {removed}"
    );
    assert!(!removed.contains("Fick tillgång med passkeyn"), "{removed}");
    assert!(
        html[reader..].contains(&format!(
            "Kan läsa, inte ändra. Fick tillgång med passkeyn {passkey_name}."
        )),
        "{html}"
    );
}

// Acceptanstesten 1, 2, 3, 5 och 14 i spec 004 som regressionstester (krav Q5). De andra
// finns i tests/browser/oauth.test.mjs.

/// Registrerar ett företag med formuläret, som utan JavaScript.
async fn register_company(browser: &Browser, number: &str, name: &str) {
    let response = browser
        .request(reqwest::Method::POST, "/foretag/nytt")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form_body(&[
            ("organisationsnummer", number),
            ("namn", name),
        ]))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn acceptance_1_start_log_and_company() {
    let mut server = Server::start();
    let line = server.wait_for_log("nås på");
    assert!(
        line.contains(&format!("och MCP på {}", server.url("/mcp"))),
        "{line}"
    );
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    register_company(&browser, "556677-8899", "Exempelbolaget AB").await;
    let html = get_page(&browser, "/foretag").await.text().await.unwrap();
    assert!(html.contains("Exempelbolaget AB"), "{html}");
}

#[tokio::test]
async fn acceptance_2_mcp_without_token() {
    let server = Server::start();
    let response = http().post(server.url("/mcp")).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        response.headers()[header::WWW_AUTHENTICATE],
        format!(
            "Bearer resource_metadata=\"{}\", scope=\"read propose\"",
            server.url("/.well-known/oauth-protected-resource/mcp")
        )
    );
}

#[tokio::test]
async fn acceptance_3_metadata_without_session() {
    let server = Server::start();
    for (path, key, value) in [
        (
            "/.well-known/oauth-protected-resource/mcp",
            "resource",
            json!(server.url("/mcp")),
        ),
        (
            "/.well-known/oauth-authorization-server",
            "issuer",
            json!(server.url("").trim_end_matches('/')),
        ),
    ] {
        let response = client_with(None)
            .get(server.url(path))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let json = json_of(response).await;
        assert_eq!(json[key], value, "{path}");
        if key == "issuer" {
            assert_eq!(json["code_challenge_methods_supported"], json!(["S256"]));
        }
    }
}

#[tokio::test]
async fn acceptance_5_the_client_lists_the_company() {
    use rmcp::{
        ServiceExt,
        model::CallToolRequestParams,
        transport::{
            StreamableHttpClientTransport,
            auth::{AuthClient, AuthorizationRequest, OAuthState},
            streamable_http_client::StreamableHttpClientTransportConfig,
        },
    };

    let mut server = Server::start();
    let (mut browser, mut device) = account(&server, "Anna Andersson", "anna@example.se").await;
    register_company(&browser, "556677-8899", "Exempelbolaget AB").await;
    let mcp = server.url("/mcp");

    let mut state = OAuthState::new(&mcp, None).await.unwrap();
    state
        .start_authorization(AuthorizationRequest::new(CALLBACK).with_client_name("Claude Code"))
        .await
        .unwrap();
    let authorize_url = state.get_authorization_url().await.unwrap();
    let query = url::Url::parse(&authorize_url)
        .unwrap()
        .query()
        .unwrap()
        .to_owned();
    let location = browser.grant(&mut device, &query).await.unwrap();
    state.handle_callback_url(&location).await.unwrap();
    let manager = state
        .into_authorization_manager()
        .expect("klienten är inloggad");
    let transport = StreamableHttpClientTransport::with_client(
        AuthClient::new(reqwest::Client::new(), manager),
        StreamableHttpClientTransportConfig::with_uri(mcp),
    );
    let client = ().serve(transport).await.unwrap();
    let result = client
        .call_tool(CallToolRequestParams::new("list_organisations"))
        .await
        .unwrap();
    let text = &result.content[0].as_text().unwrap().text;
    assert!(
        text.starts_with("Exempelbolaget AB (556677-8899)"),
        "{text}"
    );
    let line = server.wait_for_log("MCP-anrop");
    assert!(line.contains("tool=list_organisations"), "{line}");
    assert!(line.contains("user_id=1"), "{line}");

    // Claude Code klarar sig utan CORS, och Maya svarar inte med några CORS-headers.
    let response = http()
        .request(reqwest::Method::OPTIONS, server.url("/oauth/token"))
        .header(header::ORIGIN, "https://example.com")
        .send()
        .await
        .unwrap();
    assert!(
        !response
            .headers()
            .keys()
            .any(|key| key.as_str().starts_with("access-control")),
        "{:?}",
        response.headers()
    );
}

#[tokio::test]
async fn acceptance_14_foreign_origin_and_unknown_client() {
    let server = Server::start();
    let (browser, _) = account(&server, "Anna Andersson", "anna@example.se").await;
    let response = http()
        .post(server.url("/mcp"))
        .header(header::ORIGIN, "https://example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let response = get_page(&browser, "/oauth/authorize?client_id=finns-inte").await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(response.headers().get(header::LOCATION).is_none());
    let html = response.text().await.unwrap();
    assert!(html.contains("Anslutningen kan inte fortsätta"), "{html}");
}
