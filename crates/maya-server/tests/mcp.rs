//! Tester av MCP-endpointen med en riktig MCP-klient.

mod common;

use std::time::Duration;

use common::{
    OAuthTokens, Server, oauth_grant_for, oauth_grant_with, oauth_token, session, session_for,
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

    assert_eq!(client.list_all_tools().await.unwrap().len(), 3);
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

/// Bara tools som läser finns, och alla kräver scope read (krav M12, M13 och M18).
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
        ["list_organisations", "list_rakenskapsar", "system_status"]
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
        assert_eq!(client.list_all_tools().await.unwrap().len(), 3);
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

    // Med propose når anropet rmcp. Toolet finns inte än, så rmcp svarar med ett fel.
    let session = mcp_session(&server, &propose).await;
    let response = in_session(&server, &session, &propose)
        .json(&tools_call(2, "propose_kontoandringar"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 2);
    assert_eq!(message["error"]["message"], "tool not found", "{message}");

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
}
