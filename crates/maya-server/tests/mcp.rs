//! Tester av MCP-endpointen med en riktig MCP-klient.

mod common;

use std::time::Duration;

use common::{
    OAuthTokens, Server, oauth_grant_for, oauth_grant_with, oauth_token, session, session_for,
};
use maya_core::{
    Database,
    auth::{Clock, UserId},
    kontoplan::Kontoplan,
    organisation::OrganisationId,
};
use reqwest::{StatusCode, header};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, ClientConfig, ProtocolVersion},
    service::RunningService,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use sqlx::{Connection, Row, SqliteConnection};

fn transport(server: &Server, token: &str) -> StreamableHttpClientTransport<reqwest::Client> {
    StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(server.url("/mcp")).auth_header(token),
    )
}

/// Ansluter med `initialize` och session, så som dagens klienter gör, med `token`.
async fn connect_with(server: &Server, token: &str) -> RunningService<RoleClient, ClientConfig> {
    ClientConfig::default()
        .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE)
        .serve(transport(server, token))
        .await
        .unwrap()
}

/// Ansluter med en token för användaren med id 1.
async fn connect(server: &Server) -> RunningService<RoleClient, ClientConfig> {
    let token = oauth_token(server).await;
    connect_with(server, &token).await
}

#[tokio::test]
async fn client_connects() {
    let server = Server::start();

    let client = connect(&server).await;

    let info = client.peer_info().unwrap();
    let implementation = info.server_info.as_ref().unwrap();
    assert_eq!(implementation.name, "maya");
    assert_eq!(implementation.version, env!("CARGO_PKG_VERSION"));
}

/// Protokollversionen utan sessioner, som klienter går över till.
#[tokio::test]
async fn client_connects_without_session() {
    let server = Server::start();
    let token = oauth_token(&server).await;

    let client = ().serve(transport(&server, &token)).await.unwrap();

    assert_eq!(client.list_all_tools().await.unwrap().len(), 5);
}

#[tokio::test]
async fn system_status_tool_matches_the_database() {
    let server = Server::start();
    let client = connect(&server).await;

    let tools = client.list_all_tools().await.unwrap();
    let tool = tools
        .iter()
        .find(|tool| tool.name == "system_status")
        .unwrap();
    assert_eq!(
        tool.annotations.as_ref().unwrap().read_only_hint,
        Some(true)
    );
    let properties = tool.input_schema.get("properties");
    assert!(
        properties.is_none_or(|properties| properties == &json!({})),
        "{properties:?}"
    );

    let result = client
        .call_tool(CallToolRequestParams::new("system_status"))
        .await
        .unwrap();

    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    let row = sqlx::query("SELECT instance_id, created_at FROM instance")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    let expected = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "schema_version": 4,
        "instance_id": row.get::<String, _>(0),
        "created_at": row.get::<String, _>(1),
    });
    assert_eq!(result.structured_content.as_ref(), Some(&expected));
    let text = &result.content[0].as_text().unwrap().text;
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), expected);
}

#[tokio::test]
async fn system_status_tool_hides_the_cause_of_an_error() {
    let server = Server::start();
    let client = connect(&server).await;
    server.sql("DROP TABLE instance").await;

    let result = client
        .call_tool(CallToolRequestParams::new("system_status"))
        .await
        .unwrap();

    assert_eq!(result.is_error, Some(true));
    let text = &result.content[0].as_text().unwrap().text;
    assert!(!text.contains("no such table"), "{text}");
}

/// Tools som läser, och propose_kontoandringar som bara sparar ett förslag (krav M12, M13, M18,
/// M19 och M21 i spec 006).
#[tokio::test]
async fn tools_are_exposed() {
    let server = Server::start();
    let client = connect(&server).await;

    let names: Vec<_> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|tool| tool.name)
        .collect();

    assert_eq!(
        names,
        [
            "list_konton",
            "list_organisations",
            "list_rakenskapsar",
            "propose_kontoandringar",
            "system_status"
        ]
    );
}

#[tokio::test]
async fn origin_must_be_the_servers_own() {
    let server = Server::start();
    let token = oauth_token(&server).await;
    let port = server.address.rsplit(':').next().unwrap();
    let own = format!("http://127.0.0.1:{port}");
    let localhost = format!("http://localhost:{port}");

    for (origin, expected) in [
        (None, StatusCode::OK),
        (Some(own.as_str()), StatusCode::OK),
        (Some(localhost.as_str()), StatusCode::OK),
        (Some("https://example.com"), StatusCode::FORBIDDEN),
        (Some("http://127.0.0.1:1"), StatusCode::FORBIDDEN),
        (Some("null"), StatusCode::FORBIDDEN),
    ] {
        let mut request = initialize(&server).bearer_auth(&token);
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        assert_eq!(
            request.send().await.unwrap().status(),
            expected,
            "{origin:?}"
        );
    }
}

/// Skyddet mot DNS rebinding: en främmande domän som pekar på 127.0.0.1.
#[tokio::test]
async fn origin_check_covers_a_foreign_host_header() {
    let server = Server::start();

    let response = initialize(&server)
        .header(header::HOST, "example.com")
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn shutdown_closes_mcp_sessions() {
    let mut server = Server::start();
    let client = connect(&server).await;
    client.list_all_tools().await.unwrap();

    server.signal("TERM");
    let (status, elapsed) =
        tokio::task::spawn_blocking(move || server.wait_for_exit(Duration::from_secs(15)))
            .await
            .unwrap();

    assert_eq!(status.code(), Some(0));
    assert!(elapsed < Duration::from_secs(5), "tog {elapsed:?}");
}

fn initialize(server: &Server) -> reqwest::RequestBuilder {
    reqwest::Client::new()
        .post(server.url("/mcp"))
        .header(header::ACCEPT, "application/json, text/event-stream")
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" }
            }
        }))
}

/// Ett företag direkt i databasen, kopplat till `user`.
async fn organisation(server: &Server, id: &str, number: &str, name: &str, at: &str, user: i64) {
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    sqlx::query(
        "INSERT INTO organisation (id, organisationsnummer, name, registered_at, registered_by)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(number)
    .bind(name)
    .bind(at)
    .bind(user)
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO organisation_user (organisation_id, user_id, created_at) VALUES (?, ?, ?)",
    )
    .bind(id)
    .bind(user)
    .bind(at)
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
}

fn www_authenticate(response: &reqwest::Response) -> String {
    response.headers()[header::WWW_AUTHENTICATE]
        .to_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn token_is_required() {
    let server = Server::start();
    session(&server).await;
    let base = server.url("");
    let challenge = format!(
        r#"Bearer resource_metadata="{base}/.well-known/oauth-protected-resource/mcp", scope="read propose""#
    );
    let invalid = format!(
        r#"Bearer error="invalid_token", resource_metadata="{base}/.well-known/oauth-protected-resource/mcp", scope="read propose""#
    );
    let client = reqwest::Client::new();

    // Utan token, med alla metoder, och med en token i queryn.
    for request in [
        initialize(&server),
        client.get(server.url("/mcp")),
        client.delete(server.url("/mcp")),
        client
            .post(server.url("/mcp?access_token=x"))
            .json(&json!({})),
    ] {
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(www_authenticate(&response), challenge);
    }

    // En okänd, en utgången och en återkallad token.
    let expired = oauth_grant_for(&server, 1, "read").await;
    server
        .sql("UPDATE oauth_token SET expires_at = '2020-01-01T00:00:00Z' WHERE kind = 'access'")
        .await;
    let revoked = oauth_grant_for(&server, 1, "read").await;
    server
        .sql("UPDATE oauth_grant SET ended_at = '2026-12-22T11:00:00Z', end_reason = 'revoked' WHERE id = (SELECT max(id) FROM oauth_grant)")
        .await;
    for token in [
        "okand-token",
        expired.access.as_str(),
        revoked.access.as_str(),
    ] {
        let response = initialize(&server).bearer_auth(token).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{token}");
        assert_eq!(www_authenticate(&response), invalid, "{token}");
    }

    // En token som gavs innan servern startades om med en annan offentlig adress.
    let other = oauth_grant_for(&server, 1, "read").await;
    let response = initialize(&server)
        .bearer_auth(&other.access)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let address = format!("127.0.0.1:{}", free_port());
    let data_dir = server.into_data_dir();
    let _server = Server::start_in(
        data_dir,
        &[
            "--listen",
            &address,
            "--public-url",
            "https://maya.example.se",
        ],
    );
    let response = reqwest::Client::new()
        .post(format!("http://{address}/mcp"))
        .header(header::HOST, "maya.example.se")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .bearer_auth(&other.access)
        .json(&initialize_body())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        www_authenticate(&response),
        r#"Bearer error="invalid_token", resource_metadata="https://maya.example.se/.well-known/oauth-protected-resource/mcp", scope="read propose""#
    );
}

#[tokio::test]
async fn origin_is_checked_before_the_token() {
    let server = Server::start();
    let token = oauth_token(&server).await;

    for request in [initialize(&server), initialize(&server).bearer_auth(&token)] {
        let response = request
            .header(header::ORIGIN, "https://example.com")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn origin_and_host_of_the_public_url() {
    let port = free_port();
    let address = format!("127.0.0.1:{port}");
    let data_dir = tempfile::tempdir().unwrap();
    let server = Server::start_in(
        data_dir,
        &[
            "--listen",
            &address,
            "--public-url",
            "https://maya.example.se",
        ],
    );
    session(&server).await;
    let token = oauth_grant_with(&server, 1, "read", "https://maya.example.se/mcp")
        .await
        .access;

    let response = reqwest::Client::new()
        .post(format!("http://{address}/mcp"))
        .header(header::HOST, "maya.example.se")
        .header(header::ORIGIN, "https://maya.example.se")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .bearer_auth(&token)
        .json(&initialize_body())
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn session_belongs_to_its_user() {
    let server = Server::start();
    let annas = oauth_token(&server).await;
    session_for(&server, 2).await;
    let bos = oauth_grant_for(&server, 2, "read").await.access;

    let response = initialize(&server)
        .bearer_auth(&annas)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let session = response.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let client = reqwest::Client::new();
    let in_session = |request: reqwest::RequestBuilder, token: &str| {
        request
            .header("mcp-session-id", &session)
            .header("mcp-protocol-version", "2025-06-18")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .bearer_auth(token)
    };
    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });

    for request in [
        client.post(server.url("/mcp")).json(&list),
        client.get(server.url("/mcp")),
        client.delete(server.url("/mcp")),
    ] {
        let response = in_session(request, &bos).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.text().await.unwrap(),
            "Not Found: Session not found"
        );
    }

    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let response = in_session(client.post(server.url("/mcp")).json(&initialized), &annas)
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success(), "{}", response.status());
    let response = in_session(client.post(server.url("/mcp")).json(&list), &annas)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // Utan sessioner fungerar båda.
    for token in [&annas, &bos] {
        let client = ().serve(transport(&server, token)).await.unwrap();
        assert_eq!(client.list_all_tools().await.unwrap().len(), 5);
    }
}

#[tokio::test]
async fn scope_read_is_required() {
    let server = Server::start();
    session(&server).await;
    let other: OAuthTokens = oauth_grant_for(&server, 1, "write").await;
    let read = oauth_grant_for(&server, 1, "read").await;
    let base = server.url("");

    let response = initialize(&server)
        .bearer_auth(&other.access)
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        www_authenticate(&response),
        format!(
            r#"Bearer error="insufficient_scope", scope="read", resource_metadata="{base}/.well-known/oauth-protected-resource/mcp""#
        )
    );
    let response = initialize(&server)
        .bearer_auth(&read.access)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn list_organisations_gives_each_user_their_own() {
    let server = Server::start();
    session(&server).await;
    session_for(&server, 2).await;
    organisation(
        &server,
        "AAAAAAAAAAAAAAAAAAAA1",
        "5566778899",
        "Exempelbolaget AB",
        "2026-12-21T23:30:00Z",
        1,
    )
    .await;
    organisation(
        &server,
        "AAAAAAAAAAAAAAAAAAAA2",
        "5560001116",
        "Annas andra AB",
        "2026-12-20T10:00:00Z",
        1,
    )
    .await;
    organisation(
        &server,
        "AAAAAAAAAAAAAAAAAAAA3",
        "5562223339",
        "Bos bolag AB",
        "2026-12-20T10:00:00Z",
        2,
    )
    .await;
    let annas = oauth_grant_for(&server, 1, "read").await.access;
    let bos = oauth_grant_for(&server, 2, "read").await.access;

    let anna = connect_with(&server, &annas).await;
    let tools = anna.list_all_tools().await.unwrap();
    let tool = tools
        .iter()
        .find(|t| t.name == "list_organisations")
        .unwrap();
    assert_eq!(
        tool.title
            .as_deref()
            .or(tool.annotations.as_ref().and_then(|a| a.title.as_deref())),
        Some("Företag")
    );
    assert_eq!(
        tool.annotations.as_ref().unwrap().read_only_hint,
        Some(true)
    );
    assert!(tool.description.as_deref().unwrap().contains("företag"));
    let properties = tool.input_schema.get("properties");
    assert!(properties.is_none_or(|p| p == &json!({})), "{properties:?}");

    let result = anna
        .call_tool(CallToolRequestParams::new("list_organisations"))
        .await
        .unwrap();
    assert_eq!(
        result.structured_content,
        Some(json!({ "organisations": [
            { "id": "AAAAAAAAAAAAAAAAAAAA2", "organisationsnummer": "556000-1116", "name": "Annas andra AB", "registered_at": "2026-12-20T10:00:00Z" },
            { "id": "AAAAAAAAAAAAAAAAAAAA1", "organisationsnummer": "556677-8899", "name": "Exempelbolaget AB", "registered_at": "2026-12-21T23:30:00Z" },
        ] }))
    );
    assert_eq!(
        result.content[0].as_text().unwrap().text,
        "Annas andra AB (556000-1116), registrerat 2026-12-20, id AAAAAAAAAAAAAAAAAAAA2\n\
         Exempelbolaget AB (556677-8899), registrerat 2026-12-22, id AAAAAAAAAAAAAAAAAAAA1"
    );

    let bo = connect_with(&server, &bos).await;
    let result = bo
        .call_tool(CallToolRequestParams::new("list_organisations"))
        .await
        .unwrap();
    let text = &result.content[0].as_text().unwrap().text;
    assert_eq!(
        text,
        "Bos bolag AB (556222-3339), registrerat 2026-12-20, id AAAAAAAAAAAAAAAAAAAA3"
    );

    // Utan företag.
    session_for(&server, 3).await;
    let none = connect_with(&server, &oauth_grant_for(&server, 3, "read").await.access).await;
    let result = none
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
}

#[tokio::test]
async fn list_organisations_hides_the_cause_of_an_error() {
    let server = Server::start();
    let client = connect(&server).await;
    server.sql("DROP TABLE organisation_user").await;

    let result = client
        .call_tool(CallToolRequestParams::new("list_organisations"))
        .await
        .unwrap();

    assert_eq!(result.is_error, Some(true));
    assert_eq!(
        result.content[0].as_text().unwrap().text,
        "Företagen gick inte att läsa. Orsaken står i Mayas logg."
    );
    let log = server.log();
    assert!(log.contains("no such table"), "{log}");
}

#[tokio::test]
async fn tool_calls_are_logged() {
    let mut server = Server::start();
    session(&server).await;
    let tokens = oauth_grant_for(&server, 1, "read").await;
    let client = connect_with(&server, &tokens.access).await;

    for tool in ["list_organisations", "system_status"] {
        client
            .call_tool(CallToolRequestParams::new(tool))
            .await
            .unwrap();
        let line = server.wait_for_log(&format!("tool={tool}"));
        assert!(line.contains("user_id=1"), "{line}");
        assert!(
            line.contains(&format!("grant_id={}", tokens.grant_id)),
            "{line}"
        );
    }
    assert!(!server.log().contains(&tokens.access));
}

fn initialize_body() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "0" }
        }
    })
}

/// En ledig port på 127.0.0.1.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Ett företag registrerat med formuläret, med sin fil. Svarar med id:t.
async fn register(server: &Server, token: &str, number: &str, name: &str) -> String {
    let response = common::client_with(Some(token))
        .post(server.url("/foretag/nytt"))
        .header(header::ORIGIN, server.url(""))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([("organisationsnummer", number), ("namn", name)])
                .finish(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .trim_start_matches("/foretag/")
        .to_owned()
}

/// Anropar en server function med webbens session.
async fn call(server: &Server, token: &str, endpoint: &str, body: Value) -> Value {
    let mut browser = common::Browser::new(server);
    browser.cookie = Some(token.to_owned());
    browser
        .call(&format!("/api/{endpoint}"), body)
        .await
        .unwrap()
}

async fn call_list_rakenskapsar(
    client: &RunningService<RoleClient, ClientConfig>,
    id: &str,
) -> rmcp::model::CallToolResult {
    client
        .call_tool(
            CallToolRequestParams::new("list_rakenskapsar").with_arguments(
                json!({ "organisation_id": id })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap()
}

fn text(result: &rmcp::model::CallToolResult) -> &str {
    &result.content[0].as_text().unwrap().text
}

/// Krav M15 och M18: det nya toolet och beskrivningarna.
#[tokio::test]
async fn list_rakenskapsar_tool() {
    let server = Server::start();
    let client = connect(&server).await;
    let base = server.url("");

    let tools = client.list_all_tools().await.unwrap();
    let tool = tools
        .iter()
        .find(|tool| tool.name == "list_rakenskapsar")
        .unwrap();
    assert_eq!(tool.title.as_deref(), Some("Räkenskapsår"));
    assert_eq!(
        tool.annotations.as_ref().unwrap().read_only_hint,
        Some(true)
    );
    let schema = Value::Object((*tool.input_schema).clone());
    assert_eq!(
        schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["organisation_id"],
        "{schema}"
    );
    assert_eq!(schema["required"], json!(["organisation_id"]), "{schema}");
    let description = tool.description.as_deref().unwrap();
    assert!(
        description.contains(&format!("{base}/foretag/<id>")),
        "{description}"
    );
    assert!(
        description.contains("läggs till, stängs och tas bort i webben"),
        "{description}"
    );
    let organisations = tools
        .iter()
        .find(|tool| tool.name == "list_organisations")
        .unwrap();
    assert!(
        organisations
            .description
            .as_deref()
            .unwrap()
            .contains("list_rakenskapsar"),
        "{organisations:?}"
    );

    // En token utan read kommer inte fram till något tool.
    let write = oauth_grant_for(&server, 1, "write").await;
    let response = initialize(&server)
        .bearer_auth(&write.access)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

/// Krav M16 och M17: svaret från list_rakenskapsar.
#[tokio::test]
async fn list_rakenskapsar() {
    let mut server = Server::launch(&[], &[("MAYA_TODAY", "2026-12-22")], "nås på http");
    let annas = session(&server).await;
    let bos = session_for(&server, 2).await;
    let anna_id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let bo_id = register(&server, &bos, "556000-1116", "Bos bolag AB").await;
    let empty_id = register(&server, &annas, "556222-3338", "Annas andra AB").await;
    let first = |forsta: bool, start: &str, slut: &str| json!({ "foretagsform": "aktiebolag", "svar": "", "forsta": forsta, "start": start, "slut": slut });
    call(
        &server,
        &annas,
        "add_first_rakenskapsar",
        json!({ "id": anna_id, "input": first(true, "2025-07-15", "2026-06-30") }),
    )
    .await;
    call(
        &server,
        &annas,
        "add_next_rakenskapsar",
        json!({ "id": anna_id, "start": "2025-07-15" }),
    )
    .await;
    call(
        &server,
        &annas,
        "close_rakenskapsar",
        json!({ "id": anna_id, "start": "2025-07-15" }),
    )
    .await;
    call(
        &server,
        &bos,
        "add_first_rakenskapsar",
        json!({ "id": bo_id, "input": first(false, "2026-01-01", "2026-12-31") }),
    )
    .await;

    let anna = connect_with(&server, &oauth_grant_for(&server, 1, "read").await.access).await;
    let bo = connect_with(&server, &oauth_grant_for(&server, 2, "read").await.access).await;

    let result = call_list_rakenskapsar(&anna, &anna_id).await;
    assert_eq!(result.is_error, Some(false));
    assert_eq!(
        text(&result),
        "Aktiebolag, räkenskapsår 1 juli – 30 juni\n2026-07-01 – 2027-06-30, öppet\n2025-07-15 – 2026-06-30, stängt 2026-12-22, företagets första räkenskapsår"
    );
    let structured = result.structured_content.unwrap();
    let closed_at = structured["rakenskapsar"][1]["stangt_at"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        closed_at.starts_with("2026-12-22T") && closed_at.ends_with('Z'),
        "{closed_at}"
    );
    assert_eq!(
        structured,
        json!({
            "foretagsform": "Aktiebolag",
            "kalenderar": false,
            "rakenskapsar": [
                { "start": "2026-07-01", "slut": "2027-06-30", "status": "öppet", "forsta": false, "stangt_at": null },
                { "start": "2025-07-15", "slut": "2026-06-30", "status": "stängt", "forsta": true, "stangt_at": closed_at },
            ],
        })
    );

    // Var och en ser sitt eget företag.
    let result = call_list_rakenskapsar(&bo, &bo_id).await;
    assert_eq!(
        text(&result),
        "Aktiebolag, räkenskapsår Kalenderår\n2026-01-01 – 2026-12-31, öppet"
    );

    // Den andra användarens företag, ett okänt id och ett som inte är ett NanoID.
    let mut answers = Vec::new();
    for id in [bo_id.as_str(), "V1StGXR8_Z5jdHi6B-myT", "inte ett id"] {
        let result = call_list_rakenskapsar(&anna, id).await;
        assert_eq!(result.is_error, Some(true), "{id}");
        assert!(result.structured_content.is_none(), "{id}");
        answers.push(text(&result).to_owned());
    }
    assert_eq!(
        answers[0],
        "Företaget finns inte i Maya, eller så har du inte tillgång till det."
    );
    assert!(
        answers.iter().all(|answer| answer == &answers[0]),
        "{answers:?}"
    );

    // Utan år.
    let result = call_list_rakenskapsar(&anna, &empty_id).await;
    assert_eq!(result.is_error, Some(false));
    assert_eq!(
        text(&result),
        format!(
            "Företaget har inget räkenskapsår i Maya än. Lägg till det på {}/foretag/{empty_id}.",
            server.url("")
        )
    );
    assert_eq!(
        result.structured_content,
        Some(json!({ "foretagsform": null, "kalenderar": false, "rakenskapsar": [] }))
    );

    // En oläsbar fil.
    let path = server.data_dir.path().join(format!("org/{anna_id}.db"));
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let result = call_list_rakenskapsar(&anna, &anna_id).await;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(result.is_error, Some(true));
    assert_eq!(
        text(&result),
        "Räkenskapsåren gick inte att läsa. Orsaken står i Mayas logg."
    );
    let line = server.wait_for_log("ERROR");
    assert!(line.contains(&anna_id), "{line}");
}

/// Punkt 11 i acceptanstestet med klienten i testet i stället för Claude Code: företaget hittas
/// med list_organisations, och list_rakenskapsar ger två år, det ena stängt.
#[tokio::test]
async fn acceptance_11() {
    let mut server = Server::launch(&[], &[("MAYA_TODAY", "2026-12-22")], "nås på http");
    let token = session(&server).await;
    let id = register(&server, &token, "556677-8899", "Exempelbolaget AB").await;
    call(
        &server,
        &token,
        "add_first_rakenskapsar",
        json!({ "id": id, "input": { "foretagsform": "aktiebolag", "svar": "", "forsta": true,
            "start": "2025-07-15", "slut": "2026-06-30" } }),
    )
    .await;
    call(
        &server,
        &token,
        "add_next_rakenskapsar",
        json!({ "id": id, "start": "2025-07-15" }),
    )
    .await;
    call(
        &server,
        &token,
        "close_rakenskapsar",
        json!({ "id": id, "start": "2025-07-15" }),
    )
    .await;
    let client = connect_with(&server, &oauth_grant_for(&server, 1, "read").await.access).await;

    let organisations = client
        .call_tool(CallToolRequestParams::new("list_organisations"))
        .await
        .unwrap();
    let found = organisations.structured_content.unwrap()["organisations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|organisation| organisation["name"] == "Exempelbolaget AB")
        .map(|organisation| organisation["id"].as_str().unwrap().to_owned())
        .unwrap();
    assert_eq!(found, id);
    let result = call_list_rakenskapsar(&client, &found).await;

    let years = result.structured_content.unwrap()["rakenskapsar"].clone();
    let years: Vec<_> = years
        .as_array()
        .unwrap()
        .iter()
        .map(|year| {
            format!(
                "{} – {} {}",
                year["start"].as_str().unwrap(),
                year["slut"].as_str().unwrap(),
                year["status"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        years,
        [
            "2026-07-01 – 2027-06-30 öppet",
            "2025-07-15 – 2026-06-30 stängt"
        ]
    );
    for tool in ["list_organisations", "list_rakenskapsar"] {
        let line = server.wait_for_log(&format!("tool={tool}"));
        assert!(line.contains("user_id=1"), "{line}");
    }
}

/// En MCP-session med `initialize` och `notifications/initialized`, som dagens klienter gör.
/// Svarar med sessionens id.
async fn mcp_session(server: &Server, token: &str) -> String {
    let response = initialize(server).bearer_auth(token).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let session = response.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    response.text().await.unwrap();
    let response = in_session(server, &session, token)
        .json(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success(), "{}", response.status());
    session
}

fn in_session(server: &Server, session: &str, token: &str) -> reqwest::RequestBuilder {
    reqwest::Client::new()
        .post(server.url("/mcp"))
        .header("mcp-session-id", session)
        .header("mcp-protocol-version", "2025-06-18")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .bearer_auth(token)
}

/// Svaret med `id` i en ström med server-sent events, eller i ett svar med JSON.
fn message_with_id(text: &str, id: i64) -> Value {
    text.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(str::trim)
        .filter(|data| !data.is_empty())
        .filter_map(|data| serde_json::from_str::<Value>(data).ok())
        .find(|message| message["id"] == id)
        .unwrap_or_else(|| serde_json::from_str(text).unwrap_or_else(|_| panic!("{text}")))
}

fn tools_call(id: i64, name: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": { "name": name, "arguments": {} }
    })
}

/// Krav M24 och risk R3: `bearer` läser anropet och svarar 403 innan rmcp får det.
#[tokio::test]
async fn propose_needs_scope() {
    let server = Server::start();
    let cookie = session(&server).await;
    let read = oauth_grant_for(&server, 1, "read").await.access;
    let propose = oauth_grant_for(&server, 1, "read propose").await.access;
    let base = server.url("");

    // Med bara read: 403 med utmaningen, och andra tools fungerar i samma session.
    let session = mcp_session(&server, &read).await;
    let response = in_session(&server, &session, &read)
        .json(&tools_call(2, "propose_kontoandringar"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        www_authenticate(&response),
        format!(
            r#"Bearer error="insufficient_scope", scope="read propose", resource_metadata="{base}/.well-known/oauth-protected-resource/mcp""#
        )
    );
    let response = in_session(&server, &session, &read)
        .json(&tools_call(3, "list_organisations"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 3);
    assert!(message["result"]["content"].is_array(), "{message}");

    // Med propose når anropet rmcp, och toolet svarar.
    let session = mcp_session(&server, &propose).await;
    let response = in_session(&server, &session, &propose)
        .json(&tools_call(2, "propose_kontoandringar"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 2);
    // Toolet finns, och rmcp säger att argumenten saknas.
    assert_eq!(message["result"]["isError"], true, "{message}");
    assert_eq!(
        message["result"]["content"][0]["text"],
        "failed to deserialize parameters: missing field `organisation_id`",
        "{message}"
    );

    // Ett anrop över 4 MiB, och ett som inte är JSON.
    let big = json!({
        "jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": { "name": "list_organisations", "arguments": { "x": "x".repeat(4 * 1024 * 1024) } }
    });
    let response = in_session(&server, &session, &read)
        .json(&big)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    // Samma svar som rmcp gav före kontrollen i bearer.
    let response = in_session(&server, &session, &read)
        .header(header::CONTENT_TYPE, "application/json")
        .body("inte json")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let message: Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
    assert_eq!(message["error"]["code"], -32700, "{message}");

    // Anropet byggs upp igen med samma bytes: argumenten kommer fram oförändrade.
    let id = register(&server, &cookie, "556677-8899", "Exempelbolaget AB").await;
    let response = in_session(&server, &session, &read)
        .json(&json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": { "name": "list_rakenskapsar", "arguments": { "organisation_id": id } }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 5);
    let text = message["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains(&format!("/foretag/{id}")), "{message}");

    // Med kontoplan: list_konton fungerar med bara read, och propose_kontoandringar ger 403.
    create_kontoplan(&server, 1, &id).await;
    let session = mcp_session(&server, &read).await;
    let list = json!({
        "jsonrpc": "2.0", "id": 6, "method": "tools/call",
        "params": { "name": "list_konton", "arguments": { "organisation_id": id } }
    });
    let response = in_session(&server, &session, &read)
        .json(&list)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 6);
    assert_eq!(message["result"]["isError"], false, "{message}");
    let arguments = json!({
        "organisation_id": id,
        "motivering": "Konto för molntjänster.",
        "andringar": [{ "typ": "lagg_till", "nummer": 6995, "namn": "Molntjänster" }]
    });
    let response = in_session(&server, &session, &read)
        .json(&json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": { "name": "propose_kontoandringar", "arguments": arguments }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // Krav G9 och fyndet om dubbla nycklar: med name två gånger sparas inget förslag med bara
    // read. bearer läser det sista värdet som serde_json. Står propose_kontoandringar sist
    // svarar bearer 403. Står det först når anropet rmcp, som nekar en nyckel som står två
    // gånger.
    let mut answers = Vec::new();
    for (n, (first, last)) in [
        ("propose_kontoandringar", "list_konton"),
        ("list_konton", "propose_kontoandringar"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = 8 + i64::try_from(n).unwrap();
        let body = format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{first}","name":"{last}","arguments":{arguments}}}}}"#
        );
        let response = in_session(&server, &session, &read)
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        if last == "propose_kontoandringar" {
            assert_eq!(status, StatusCode::FORBIDDEN, "{text}");
            answers.push(format!("{first}, {last}: {status}"));
        } else {
            assert_eq!(status, StatusCode::OK, "{text}");
            let message = message_with_id(&text, id);
            assert_eq!(message["error"]["code"], -32602, "{message}");
            assert_eq!(
                message["error"]["message"], "invalid parameters for tools/call",
                "{message}"
            );
            answers.push(format!("{first}, {last}: {status} {message}"));
        }
    }
    println!("{}", answers.join("\n"));
    assert_eq!(org_count(&server, &id, "forslag").await, 0);

    // Med read propose sparas förslaget.
    let session = mcp_session(&server, &propose).await;
    let response = in_session(&server, &session, &propose)
        .json(&json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": { "name": "propose_kontoandringar", "arguments": arguments }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 10);
    assert_eq!(
        message["result"]["structuredContent"]["status"], "vantar",
        "{message}"
    );
    assert_eq!(org_count(&server, &id, "forslag").await, 1);
}

/// En kontoplan från urvalet för företaget `id`, skapad av användaren `user` med samma funktion
/// som webben använder.
async fn create_kontoplan(server: &Server, user: i64, id: &str) {
    kontoplan_core(server)
        .await
        .create(UserId(user), &OrganisationId::parse(id).unwrap())
        .await
        .unwrap();
}

async fn kontoplan_core(server: &Server) -> Kontoplan {
    let db = Database::open(server.data_dir.path()).await.unwrap();
    Kontoplan::new(&db, Clock::default())
}

fn org_url(server: &Server, id: &str) -> String {
    format!(
        "sqlite://{}",
        server
            .data_dir
            .path()
            .join(format!("org/{id}.db"))
            .display()
    )
}

/// Antalet rader i en tabell i företagets fil.
async fn org_count(server: &Server, id: &str, table: &str) -> i64 {
    let mut conn = SqliteConnection::connect(&org_url(server, id))
        .await
        .unwrap();
    let count = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    count
}

/// Ett värde ur företagets fil.
async fn org_scalar(server: &Server, id: &str, query: &str) -> Value {
    let mut conn = SqliteConnection::connect(&org_url(server, id))
        .await
        .unwrap();
    let value: String =
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT json_array(({query}))")))
            .fetch_one(&mut conn)
            .await
            .unwrap();
    conn.close().await.unwrap();
    serde_json::from_str::<Value>(&value).unwrap()[0].clone()
}

async fn call_tool(
    client: &RunningService<RoleClient, ClientConfig>,
    name: &'static str,
    arguments: Value,
) -> rmcp::model::CallToolResult {
    client
        .call_tool(
            CallToolRequestParams::new(name).with_arguments(arguments.as_object().unwrap().clone()),
        )
        .await
        .unwrap()
}

fn sorted_keys(object: &Value) -> Vec<String> {
    let mut keys: Vec<_> = object.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

const NOT_FOUND: &str = "Företaget finns inte i Maya, eller så har du inte tillgång till det.";

/// Krav M19, M21 och M26: titlar, märkning och beskrivningar.
#[tokio::test]
async fn konto_tools_are_described() {
    let server = Server::start();
    let client = connect(&server).await;
    let base = server.url("");

    let tools = client.list_all_tools().await.unwrap();
    let tool = |name: &str| tools.iter().find(|tool| tool.name == name).unwrap().clone();

    let list = tool("list_konton");
    assert_eq!(list.title.as_deref(), Some("Kontoplan"));
    let annotations = list.annotations.as_ref().unwrap();
    assert_eq!(annotations.read_only_hint, Some(true));
    assert_eq!(annotations.open_world_hint, Some(false));
    assert!(list.output_schema.is_some());
    let schema = Value::Object((*list.input_schema).clone());
    assert_eq!(
        sorted_keys(&schema["properties"]),
        ["inaktiva", "klass", "organisation_id", "sok"],
        "{schema}"
    );
    assert_eq!(schema["required"], json!(["organisation_id"]), "{schema}");
    let description = list.description.as_deref().unwrap();
    for part in [
        "urval ur BAS 2026 för aktiebolag",
        "propose_kontoandringar",
        "godkänns av användaren i webben",
        "Utan klass och sok kommer alla konton",
        "fler än 180 konton",
    ] {
        assert!(description.contains(part), "{part}: {description}");
    }

    let propose = tool("propose_kontoandringar");
    assert_eq!(
        propose.title.as_deref(),
        Some("Föreslå ändringar i kontoplanen")
    );
    let annotations = propose.annotations.as_ref().unwrap();
    assert_eq!(annotations.read_only_hint, Some(false));
    assert_eq!(annotations.destructive_hint, Some(false));
    assert_eq!(annotations.idempotent_hint, Some(false));
    assert_eq!(annotations.open_world_hint, Some(false));
    assert!(propose.output_schema.is_some());
    let schema = Value::Object((*propose.input_schema).clone());
    assert_eq!(
        sorted_keys(&schema["properties"]),
        ["andringar", "motivering", "organisation_id"],
        "{schema}"
    );
    let description = propose.description.as_deref().unwrap();
    for part in [
        format!("{base}/foretag/<id>/kontoplan"),
        "Inget ändras förrän användaren har godkänt förslaget".to_owned(),
        "på svenska".to_owned(),
    ] {
        assert!(description.contains(&part), "{part}: {description}");
    }
    assert!(!description.contains("<issuer>"), "{description}");

    let organisations = tool("list_organisations");
    let description = organisations.description.as_deref().unwrap();
    for part in ["list_rakenskapsar", "list_konton", "propose_kontoandringar"] {
        assert!(description.contains(part), "{part}: {description}");
    }
}

/// Krav M19 och M20: svaret från list_konton, för två användare och med filtren.
#[tokio::test]
async fn list_konton() {
    let server = Server::start();
    let annas = session(&server).await;
    let bos = session_for(&server, 2).await;
    let anna_id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let bo_id = register(&server, &bos, "556000-1116", "Bos bolag AB").await;
    let empty_id = register(&server, &annas, "556222-3338", "Annas andra AB").await;
    create_kontoplan(&server, 1, &anna_id).await;
    create_kontoplan(&server, 2, &bo_id).await;
    let anna = connect_with(&server, &oauth_grant_for(&server, 1, "read").await.access).await;
    let bo = connect_with(&server, &oauth_grant_for(&server, 2, "read").await.access).await;
    let base = server.url("");

    let result = call_tool(&anna, "list_konton", json!({ "organisation_id": anna_id })).await;
    assert_eq!(result.is_error, Some(false));
    let body = text(&result);
    let lines: Vec<_> = body.lines().collect();
    assert_eq!(
        lines[0],
        "BAS 2026, urval för aktiebolag, 130 konton. Inga förslag väntar på godkännande."
    );
    assert_eq!(lines.len(), 131);
    assert!(lines.contains(&"1930 Företagskonto"), "{body}");
    assert_eq!(lines[1], "1220 Inventarier, verktyg och installationer");
    let structured = result.structured_content.clone().unwrap();
    assert_eq!(
        structured["kontoplan"],
        json!({
            "kalla": "Mayas kontoplan för aktiebolag, version 1, BAS 2026 v 1.1",
            "antal_konton": 130,
            "inaktiva": 0,
        })
    );
    assert_eq!(structured["kontogrupper"].as_array().unwrap().len(), 70);
    assert_eq!(
        structured["kontogrupper"][0],
        json!({ "nummer": 10, "namn": "Immateriella anläggningstillgångar" })
    );
    assert_eq!(structured["konton"].as_array().unwrap().len(), 130);
    let konto_1930 = structured["konton"]
        .as_array()
        .unwrap()
        .iter()
        .find(|konto| konto["nummer"] == 1930)
        .unwrap();
    assert_eq!(
        konto_1930,
        &json!({ "nummer": 1930, "namn": "Företagskonto", "aktiv": true, "kontogrupp": 19, "eget": false })
    );
    assert_eq!(structured["forslag_som_vantar"], 0);

    // Ett inaktivt konto, ett eget konto och ett förslag som väntar.
    let core = kontoplan_core(&server).await;
    let anna_org = OrganisationId::parse(&anna_id).unwrap();
    core.change(UserId(1), &anna_org, 1940, "Övriga bankkonton", false)
        .await
        .unwrap();
    core.add(
        UserId(1),
        &anna_org,
        &maya_core::kontoplan::NyttKonto {
            nummer: "6994".to_owned(),
            namn: "Testkonto".to_owned(),
        },
    )
    .await
    .unwrap();
    let proposer = connect_with(
        &server,
        &oauth_grant_for(&server, 1, "read propose").await.access,
    )
    .await;
    let saved = call_tool(
        &proposer,
        "propose_kontoandringar",
        json!({ "organisation_id": anna_id, "motivering": "Molntjänster.",
                "andringar": [{ "typ": "lagg_till", "nummer": 6995, "namn": "Molntjänster" }] }),
    )
    .await;
    assert_eq!(saved.is_error, Some(false), "{saved:?}");
    let result = call_tool(&anna, "list_konton", json!({ "organisation_id": anna_id })).await;
    let body = text(&result);
    let lines: Vec<_> = body.lines().collect();
    assert_eq!(
        lines[0],
        "BAS 2026, urval för aktiebolag, 131 konton, varav 1 inaktivt, visar 130. 1 förslag väntar på godkännande."
    );
    assert!(lines.contains(&"6994 Testkonto, eget konto"), "{body}");
    assert!(!body.contains("1940"), "{body}");
    assert_eq!(
        result.structured_content.as_ref().unwrap()["forslag_som_vantar"],
        1
    );
    let result = call_tool(
        &anna,
        "list_konton",
        json!({ "organisation_id": anna_id, "inaktiva": true }),
    )
    .await;
    let body = text(&result);
    assert!(
        body.starts_with("BAS 2026, urval för aktiebolag, 131 konton, varav 1 inaktivt. "),
        "{body}"
    );
    assert!(
        body.lines()
            .any(|line| line == "1940 Övriga bankkonton, inaktivt"),
        "{body}"
    );

    // Filtren.
    let numbers = |result: &rmcp::model::CallToolResult| -> Vec<u64> {
        result.structured_content.as_ref().unwrap()["konton"]
            .as_array()
            .unwrap()
            .iter()
            .map(|konto| konto["nummer"].as_u64().unwrap())
            .collect()
    };
    let result = call_tool(
        &anna,
        "list_konton",
        json!({ "organisation_id": anna_id, "klass": 1, "sok": "1930" }),
    )
    .await;
    assert_eq!(numbers(&result), [1930]);
    assert_eq!(
        text(&result),
        "BAS 2026, urval för aktiebolag, 131 konton, varav 1 inaktivt, visar 1. 1 förslag väntar på godkännande.\n1930 Företagskonto"
    );
    let result = call_tool(
        &anna,
        "list_konton",
        json!({ "organisation_id": anna_id, "sok": "övriga externa" }),
    )
    .await;
    assert_eq!(numbers(&result), [6590, 6990, 6991, 6992]);
    let result = call_tool(
        &anna,
        "list_konton",
        json!({ "organisation_id": anna_id, "klass": 3 }),
    )
    .await;
    assert!(numbers(&result).iter().all(|n| (3000..4000).contains(n)));

    // Var och en ser sitt eget företag.
    let result = call_tool(&bo, "list_konton", json!({ "organisation_id": bo_id })).await;
    assert!(
        text(&result).starts_with("BAS 2026, urval för aktiebolag, 130 konton. Inga förslag"),
        "{}",
        text(&result)
    );
    for id in [bo_id.as_str(), "V1StGXR8_Z5jdHi6B-myT", "inte ett id"] {
        let result = call_tool(&anna, "list_konton", json!({ "organisation_id": id })).await;
        assert_eq!(result.is_error, Some(true), "{id}");
        assert!(result.structured_content.is_none(), "{id}");
        assert_eq!(text(&result), NOT_FOUND, "{id}");
    }

    // Utan kontoplan.
    let result = call_tool(&anna, "list_konton", json!({ "organisation_id": empty_id })).await;
    assert_eq!(result.is_error, Some(false));
    assert_eq!(
        text(&result),
        format!(
            "Företaget har ingen kontoplan i Maya än. Användaren skapar den på {base}/foretag/{empty_id}/kontoplan/ny."
        )
    );
    assert_eq!(
        result.structured_content,
        Some(
            json!({ "kontoplan": null, "kontogrupper": [], "konton": [], "forslag_som_vantar": 0 })
        )
    );
}

/// Krav M22 och M25: ett giltigt förslag sparas med tillgången och programmets namn.
#[tokio::test]
async fn propose_saves() {
    let server = Server::start();
    let annas = session(&server).await;
    let bos = session_for(&server, 2).await;
    let anna_id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let bo_id = register(&server, &bos, "556000-1116", "Bos bolag AB").await;
    create_kontoplan(&server, 1, &anna_id).await;
    create_kontoplan(&server, 2, &bo_id).await;
    let tokens = oauth_grant_for(&server, 1, "read propose").await;
    let client = connect_with(&server, &tokens.access).await;
    let base = server.url("");
    let konton_before = org_scalar(
        &server,
        &anna_id,
        "SELECT group_concat(nummer || ' ' || namn || ' ' || aktiv, '|') FROM konto",
    )
    .await;

    let result = call_tool(
        &client,
        "propose_kontoandringar",
        json!({
            "organisation_id": anna_id,
            "motivering": "Företaget betalar för molntjänster varje månad.",
            "andringar": [
                { "typ": "lagg_till", "nummer": 6995, "namn": "Molntjänster" },
                { "typ": "byt_namn", "nummer": 1930, "namn": "Bankkonto" },
                { "typ": "inaktivera", "nummer": 1940 },
            ]
        }),
    )
    .await;

    assert_eq!(result.is_error, Some(false), "{result:?}");
    let url = format!("{base}/foretag/{anna_id}/kontoplan#forslag-1");
    assert_eq!(
        text(&result),
        format!(
            "Förslaget är sparat och väntar på godkännande. Inget i kontoplanen har ändrats. Användaren godkänner eller avvisar det på {url}."
        )
    );
    assert_eq!(
        result.structured_content,
        Some(json!({ "id": 1, "status": "vantar", "url": url }))
    );
    assert_eq!(
        org_scalar(
            &server,
            &anna_id,
            "SELECT grant_id || ' ' || client_id || ' ' || client_name || ' ' || user_id || ' ' || status FROM forslag"
        )
        .await,
        json!(format!("{} {} Claude Code 1 vantar", tokens.grant_id, tokens.client_id))
    );
    assert_eq!(
        org_scalar(
            &server,
            &anna_id,
            "SELECT group_concat(ordning || ' ' || typ || ' ' || nummer || ' ' || coalesce(namn, '-'), '|') FROM forslag_andring"
        )
        .await,
        json!("1 lagg_till 6995 Molntjänster|2 byt_namn 1930 Bankkonto|3 inaktivera 1940 -")
    );
    // Kontoplanen är oförändrad.
    assert_eq!(
        org_scalar(
            &server,
            &anna_id,
            "SELECT group_concat(nummer || ' ' || namn || ' ' || aktiv, '|') FROM konto"
        )
        .await,
        konton_before
    );

    // Den andra användarens företag och ett okänt id.
    for id in [bo_id.as_str(), "V1StGXR8_Z5jdHi6B-myT", "inte ett id"] {
        let result = call_tool(
            &client,
            "propose_kontoandringar",
            json!({ "organisation_id": id, "motivering": "Molntjänster.",
                    "andringar": [{ "typ": "lagg_till", "nummer": 6995, "namn": "Molntjänster" }] }),
        )
        .await;
        assert_eq!(result.is_error, Some(true), "{id}");
        assert!(result.structured_content.is_none(), "{id}");
        assert_eq!(text(&result), NOT_FOUND, "{id}");
    }
    assert_eq!(org_count(&server, &anna_id, "forslag").await, 1);
    assert_eq!(org_count(&server, &bo_id, "forslag").await, 0);
}

/// Krav M23 och G3: ett ogiltigt förslag ger en rad per fel och sparas inte.
#[tokio::test]
async fn propose_rejects() {
    let server = Server::start();
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let empty_id = register(&server, &annas, "556222-3338", "Annas andra AB").await;
    create_kontoplan(&server, 1, &id).await;
    let core = kontoplan_core(&server).await;
    let org = OrganisationId::parse(&id).unwrap();
    core.change(UserId(1), &org, 1910, "Kassa", false)
        .await
        .unwrap();
    core.change(UserId(1), &org, 1940, "Övriga bankkonton", false)
        .await
        .unwrap();
    let client = connect_with(
        &server,
        &oauth_grant_for(&server, 1, "read propose").await.access,
    )
    .await;
    let base = server.url("");
    let propose = |id: String, motivering: String, andringar: Value| {
        let client = &client;
        async move {
            let result = call_tool(
                client,
                "propose_kontoandringar",
                json!({ "organisation_id": id, "motivering": motivering, "andringar": andringar }),
            )
            .await;
            assert_eq!(result.is_error, Some(true), "{result:?}");
            assert!(result.structured_content.is_none(), "{result:?}");
            text(&result).to_owned()
        }
    };
    let events_before = org_count(&server, &id, "kontohandelse").await;

    let text = propose(
        id.clone(),
        "Rätta kontoplanen.".to_owned(),
        json!([
            { "typ": "lagg_till", "nummer": 6995, "namn": "Molntjänster" },
            { "typ": "lagg_till", "nummer": 1930, "namn": "Bank" },
            { "typ": "lagg_till", "nummer": 1910, "namn": "Kassa" },
            { "typ": "ta_bort", "nummer": 6000 },
            { "typ": "lagg_till", "nummer": 999, "namn": "Fel" },
            { "typ": "byt_namn", "nummer": 6990 },
            { "typ": "byt_namn", "nummer": 6991, "namn": "x".repeat(201) },
            { "typ": "byt_namn", "nummer": 6992, "namn": "Två\nrader" },
            { "typ": "inaktivera", "nummer": 2440 },
            { "typ": "aktivera", "nummer": 2440 },
            { "typ": "aktivera", "nummer": 6590 },
            { "typ": "inaktivera", "nummer": 1940 },
            { "typ": "byt_namn", "nummer": 1220, "namn": "Inventarier, verktyg och installationer" },
            { "typ": "lagg_till", "nummer": 9000, "namn": "Fel" },
        ]),
    )
    .await;
    assert_eq!(
        text,
        "Förslaget är inte sparat.\n\
         Ändring 2: konto 1930 finns redan (Företagskonto).\n\
         Ändring 3: konto 1910 finns redan (Kassa), inaktivt.\n\
         Ändring 4: konto 6000 finns inte.\n\
         Ändring 5: konto 999 ska vara fyra siffror mellan 1000 och 8999.\n\
         Ändring 6: konto 6990 saknar namn.\n\
         Ändring 7: konto 6991 namnet är längre än 200 tecken.\n\
         Ändring 8: konto 6992 namnet har radbrytningar eller andra styrtecken.\n\
         Ändring 9: konto 2440 numret står i flera ändringar.\n\
         Ändring 10: konto 2440 numret står i flera ändringar.\n\
         Ändring 11: konto 6590 är redan aktivt.\n\
         Ändring 12: konto 1940 är redan inaktivt.\n\
         Ändring 13: konto 1220 heter redan Inventarier, verktyg och installationer.\n\
         Ändring 14: konto 9000 ska vara fyra siffror mellan 1000 och 8999."
    );

    // En typ som inte finns och ett nummer som inte är ett heltal tolkas inte av rmcp, och
    // svaret är ett fel från rmcp (fyndet om M21 och M23).
    for andring in [
        json!({ "typ": "flytta", "nummer": 1930 }),
        json!({ "typ": "ta_bort", "nummer": "1930" }),
        json!({ "typ": "ta_bort", "nummer": 1930.5 }),
    ] {
        let result = call_tool(
            &client,
            "propose_kontoandringar",
            json!({ "organisation_id": id, "motivering": "Fel.", "andringar": [andring] }),
        )
        .await;
        assert_eq!(result.is_error, Some(true), "{andring}");
        let answer = &result.content[0].as_text().unwrap().text;
        assert!(
            answer.starts_with("failed to deserialize parameters: "),
            "{andring}: {answer}"
        );
    }

    // Fel för hela förslaget.
    let one = json!([{ "typ": "lagg_till", "nummer": 6995, "namn": "Molntjänster" }]);
    assert_eq!(
        propose(id.clone(), "  ".to_owned(), one.clone()).await,
        "Förslaget är inte sparat.\nMotiveringen saknas."
    );
    assert_eq!(
        propose(id.clone(), "å".repeat(2001), one.clone()).await,
        "Förslaget är inte sparat.\nMotiveringen är längre än 2 000 tecken."
    );
    assert_eq!(
        propose(id.clone(), "Inget.".to_owned(), json!([])).await,
        "Förslaget är inte sparat.\nFörslaget har inga ändringar."
    );
    let many: Vec<Value> = (0..101)
        .map(|n| json!({ "typ": "lagg_till", "nummer": 7000 + n, "namn": "Konto" }))
        .collect();
    assert_eq!(
        propose(id.clone(), "Många.".to_owned(), json!(many)).await,
        "Förslaget är inte sparat.\nFörslaget har fler än 100 ändringar."
    );

    // 25 ogiltiga ändringar ger 20 rader och "och 5 till".
    let invalid: Vec<Value> = (0..25)
        .map(|n| json!({ "typ": "ta_bort", "nummer": 7000 + n }))
        .collect();
    let text = propose(id.clone(), "Ta bort.".to_owned(), json!(invalid)).await;
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 22, "{text}");
    assert_eq!(lines[1], "Ändring 1: konto 7000 finns inte.");
    assert_eq!(lines[20], "Ändring 20: konto 7019 finns inte.");
    assert_eq!(lines[21], "och 5 till.");

    // Utan kontoplan.
    assert_eq!(
        propose(empty_id.clone(), "Molntjänster.".to_owned(), one.clone()).await,
        format!(
            "Företaget har ingen kontoplan i Maya än. Användaren skapar den på {base}/foretag/{empty_id}/kontoplan/ny."
        )
    );
    assert_eq!(org_count(&server, &id, "forslag").await, 0);
    assert_eq!(org_count(&server, &id, "forslag_andring").await, 0);
    assert_eq!(
        org_count(&server, &id, "kontohandelse").await,
        events_before
    );

    // Med 20 förslag som väntar.
    for _ in 0..20 {
        let result = call_tool(
            &client,
            "propose_kontoandringar",
            json!({ "organisation_id": id, "motivering": "Molntjänster.", "andringar": one }),
        )
        .await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
    }
    assert_eq!(
        propose(id.clone(), "Molntjänster.".to_owned(), one.clone()).await,
        "Företaget har redan 20 förslag som väntar. Användaren behöver godkänna eller avvisa dem först."
    );
    assert_eq!(org_count(&server, &id, "forslag").await, 20);
}

/// Krav H6 och G10: förslaget loggas med id:n, utan motiveringen och namnen.
#[tokio::test]
async fn propose_is_logged() {
    let mut server = Server::start();
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    create_kontoplan(&server, 1, &id).await;
    let tokens = oauth_grant_for(&server, 1, "read propose").await;
    let client = connect_with(&server, &tokens.access).await;

    let result = call_tool(
        &client,
        "propose_kontoandringar",
        json!({
            "organisation_id": id,
            "motivering": "Hemlig motivering om leverantören Zyxwvut.",
            "andringar": [
                { "typ": "lagg_till", "nummer": 6995, "namn": "Kontonamnet Qwertzu" },
                { "typ": "byt_namn", "nummer": 1930, "namn": "Bytt namn Asdfghj" },
            ]
        }),
    )
    .await;
    assert_eq!(result.is_error, Some(false), "{result:?}");

    let line = server.wait_for_log("förslaget är sparat");
    for part in [
        "user_id=1".to_owned(),
        format!("organisation_id={id}"),
        "forslag_id=1".to_owned(),
        format!("grant_id={}", tokens.grant_id),
    ] {
        assert!(line.contains(&part), "{part}: {line}");
    }
    let log = server.log();
    for secret in ["Zyxwvut", "Qwertzu", "Asdfghj", "Hemlig motivering"] {
        assert!(!log.contains(secret), "{secret}: {log}");
    }
    println!("{line}");
}

/// Svaret som list_konton skulle ge utan klass och sok, byggt ur svaren per kontoklass. Med
/// samma form som toolet: rubriken, en rad per konto och structured content i kompakt JSON.
fn full_answer(header: &str, parts: &[rmcp::model::CallToolResult]) -> (String, Value) {
    let mut lines = vec![header.to_owned()];
    let mut konton = Vec::new();
    for part in parts {
        lines.extend(text(part).lines().skip(1).map(str::to_owned));
        konton.extend(
            part.structured_content.as_ref().unwrap()["konton"]
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
    }
    let mut structured = parts[0].structured_content.clone().unwrap();
    structured["konton"] = Value::Array(konton);
    (lines.join("\n"), structured)
}

/// Risk R5: storleken på svaret från list_konton med 130, 300 och 1 000 konton, och gränsen
/// för när toolet kräver klass eller sok.
#[tokio::test]
async fn list_konton_size() {
    let server = Server::start();
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    create_kontoplan(&server, 1, &id).await;
    let client = connect_with(&server, &oauth_grant_for(&server, 1, "read").await.access).await;
    let urval = maya_core::kontoplan::urval::urval();

    // Nya konton med namnen ur urvalet i tur och ordning, spridda över alla kontoklasser.
    let mut conn = SqliteConnection::connect(&org_url(&server, &id))
        .await
        .unwrap();
    let mut free = (1000u16..9000)
        .step_by(7)
        .filter(|nummer| urval.konton.iter().all(|konto| konto.nummer != *nummer));
    let mut added = 130;
    let mut report = Vec::new();
    for total in [130, LIMIT, LIMIT + 1, 200, 300, 1000] {
        while added < total {
            let nummer = free.next().unwrap();
            sqlx::query(
                "INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
                 VALUES (?1, ?2, 1, (SELECT max(nummer) FROM kontogrupp WHERE nummer <= ?1 / 100), 0)",
            )
            .bind(nummer)
            .bind(urval.konton[added % urval.konton.len()].namn)
            .execute(&mut conn)
            .await
            .unwrap();
            added += 1;
        }
        let all = call_tool(&client, "list_konton", json!({ "organisation_id": id })).await;
        let mut parts = Vec::new();
        for klass in 1..=8 {
            parts.push(
                call_tool(
                    &client,
                    "list_konton",
                    json!({ "organisation_id": id, "klass": klass }),
                )
                .await,
            );
        }
        let header = format!(
            "BAS 2026, urval för aktiebolag, {} konton. Inga förslag väntar på godkännande.",
            thousands(total)
        );
        let (full_text, full_structured) = full_answer(&header, &parts);
        if total <= LIMIT {
            // Svaret är det fulla, och bygget ur kontoklasserna ger samma svar.
            assert_eq!(all.is_error, Some(false), "{total}");
            assert_eq!(text(&all), full_text, "{total}");
            assert_eq!(
                all.structured_content.as_ref(),
                Some(&full_structured),
                "{total}"
            );
        } else {
            assert_eq!(all.is_error, Some(true), "{total}");
            assert!(all.structured_content.is_none());
            let message = text(&all);
            assert!(
                message.starts_with(&format!(
                    "Kontoplanen har för många konton för ett svar utan klass eller sok: {} konton, och gränsen är {LIMIT}.",
                    thousands(total)
                )),
                "{message}"
            );
            // Med sok kommer kontona, också över gränsen.
            let result = call_tool(
                &client,
                "list_konton",
                json!({ "organisation_id": id, "sok": "1930" }),
            )
            .await;
            assert_eq!(result.is_error, Some(false), "{total}");
        }
        let text_chars = full_text.chars().count();
        let json_chars = serde_json::to_string(&full_structured)
            .unwrap()
            .chars()
            .count();
        report.push(format!(
            "{total} konton: text {text_chars} tecken, structured content {json_chars} tecken, \
             sammanlagt {} tecken, omkring {} tokens (tecken / 3)",
            text_chars + json_chars,
            (text_chars + json_chars).div_ceil(3)
        ));
    }
    conn.close().await.unwrap();
    println!("{}", report.join("\n"));
}

/// Gränsen i R5: över så många konton kräver list_konton klass eller sok.
const LIMIT: usize = 180;

fn thousands(n: usize) -> String {
    if n >= 1000 {
        format!("{} {:03}", n / 1000, n % 1000)
    } else {
        n.to_string()
    }
}

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r7wW1gFWFOEjXk";
const CHALLENGE: &str = "bwWFMyPfdG9qreDhH2lmftFx_dFeLDalzcT1gb_j68g";
const CALLBACK: &str = "http://localhost:5555/callback";

/// Frågan till `/oauth/authorize` för `client` med `scope`, som klienten bygger den.
fn authorize_query(server: &Server, client: &str, scope: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("response_type", "code"),
            ("client_id", client),
            ("redirect_uri", CALLBACK),
            ("state", "punkt-9"),
            ("scope", scope),
            ("resource", &server.url("/mcp")),
            ("code_challenge", CHALLENGE),
            ("code_challenge_method", "S256"),
        ])
        .finish()
}

/// Godkänner begäran med passkeyn och byter koden mot tokens, som klienten gör.
async fn grant_and_exchange(
    server: &Server,
    browser: &mut common::Browser,
    device: &mut maya_core::auth::soft_authenticator::SoftAuthenticator,
    client: &str,
    scope: &str,
) -> Value {
    let location = browser
        .grant(device, &authorize_query(server, client, scope))
        .await
        .unwrap();
    let code = url::Url::parse(&location)
        .unwrap()
        .query_pairs()
        .find(|(key, _)| key == "code")
        .map(|(_, value)| value.into_owned())
        .unwrap();
    let response = reqwest::Client::new()
        .post(server.url("/oauth/token"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("client_id", client),
                    ("code_verifier", VERIFIER),
                ])
                .finish(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.json().await.unwrap()
}

/// Tillgångarna i `maya.db`: scope och orsaken till att de upphörde, den äldsta först.
async fn grants(server: &Server) -> Vec<(String, Option<String>)> {
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    let rows = sqlx::query("SELECT scope, end_reason FROM oauth_grant ORDER BY id")
        .fetch_all(&mut conn)
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get("scope"), row.get("end_reason")))
        .collect();
    conn.close().await.unwrap();
    rows
}

/// Punkt 9 i acceptanstestet i spec 006 med klienten i testet i stället för Claude Code (Q8):
/// en tillgång med bara `read`, som från steg 5, får 403 med utmaningen i M24 när den föreslår
/// en ändring. Sidan "Ge tillgång" för `read propose` börjar då med meningen i W82, det nya
/// godkännandet ersätter den förra tillgången med orsaken `replaced` (O23), och förslaget sparas
/// (M22).
#[tokio::test]
async fn acceptance_9_propose_after_403() {
    let server = Server::start();
    let (mut browser, mut device) =
        common::account(&server, "Anna Andersson", "anna@example.se").await;
    let cookie = browser.cookie.clone().unwrap();
    let id = register(&server, &cookie, "556677-8899", "Exempelbolaget AB").await;
    create_kontoplan(&server, 1, &id).await;
    let response = reqwest::Client::new()
        .post(server.url("/oauth/register"))
        .json(&json!({ "client_name": "Claude Code (maya)", "redirect_uris": [CALLBACK] }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let client = response.json::<Value>().await.unwrap()["client_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Tillgången med bara read, som klienten fick i steg 5.
    let tokens = grant_and_exchange(&server, &mut browser, &mut device, &client, "read").await;
    assert_eq!(tokens["scope"], "read");
    let read = tokens["access_token"].as_str().unwrap().to_owned();

    // Klienten hittar företaget och får 403 för förslaget.
    let session = mcp_session(&server, &read).await;
    let response = in_session(&server, &session, &read)
        .json(&tools_call(2, "list_organisations"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 2);
    assert_eq!(
        message["result"]["structuredContent"]["organisations"][0]["id"], id,
        "{message}"
    );
    let arguments = json!({
        "organisation_id": id,
        "motivering": "Företaget betalar för molntjänster varje månad.",
        "andringar": [{ "typ": "lagg_till", "nummer": 6995, "namn": "Molntjänster" }]
    });
    let propose = json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": { "name": "propose_kontoandringar", "arguments": arguments }
    });
    let response = in_session(&server, &session, &read)
        .json(&propose)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        www_authenticate(&response),
        format!(
            r#"Bearer error="insufficient_scope", scope="read propose", resource_metadata="{}/.well-known/oauth-protected-resource/mcp""#,
            server.url("")
        )
    );
    assert_eq!(org_count(&server, &id, "forslag").await, 0);

    // Klienten ber om unionen av scopes, och sidan säger att programmet redan kan läsa.
    let page = browser
        .request(
            reqwest::Method::GET,
            &format!(
                "/oauth/authorize?{}",
                authorize_query(&server, &client, "read propose")
            ),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    let html = page.text().await.unwrap();
    assert!(
        html.contains(
            "class=\"app-auth__lead\">Programmet har redan tillgång att läsa. Nu ber det om att också få föreslå ändringar. Programmet kan läsa"
        ),
        "{html}"
    );

    let tokens =
        grant_and_exchange(&server, &mut browser, &mut device, &client, "read propose").await;
    assert_eq!(tokens["scope"], "read propose");
    assert_eq!(
        grants(&server).await,
        [
            ("read".to_owned(), Some("replaced".to_owned())),
            ("read propose".to_owned(), None)
        ]
    );

    let proposing = connect_with(&server, tokens["access_token"].as_str().unwrap()).await;
    let result = call_tool(&proposing, "propose_kontoandringar", arguments).await;
    assert_eq!(result.is_error, Some(false));
    let saved = result.structured_content.clone().unwrap();
    assert_eq!(saved["status"], "vantar");
    assert_eq!(
        text(&result),
        format!(
            "Förslaget är sparat och väntar på godkännande. Inget i kontoplanen har ändrats. Användaren godkänner eller avvisar det på {}/foretag/{id}/kontoplan#forslag-{}.",
            server.url(""),
            saved["id"]
        )
    );
    assert_eq!(
        org_scalar(&server, &id, "SELECT client_name FROM forslag").await,
        "Claude Code (maya)"
    );
}
