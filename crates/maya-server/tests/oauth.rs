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
        "scopes_supported": ["read"],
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
            "scopes_supported": ["read"],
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
