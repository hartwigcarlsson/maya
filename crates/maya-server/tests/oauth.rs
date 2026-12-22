//! OAuth 2.1 för MCP över HTTP: metadata, registrering, godkännande, tokens och grinden (krav Q3).

mod common;

use common::{Server, client_with, oauth_grant_for, session};
use reqwest::{StatusCode, header};
use serde_json::{Value, json};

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
