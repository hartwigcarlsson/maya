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
    leverantor::{BetalkontoInput, Filter, Leverantorer, Sort, Uppgifter, forslag::Forslag},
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

    assert_eq!(client.list_all_tools().await.unwrap().len(), 7);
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

/// Tools som läser, och propose_kontoandringar och propose_leverantor som bara sparar förslag
/// (krav M12, M13, M18, M19 och M21 i spec 006 och M27 och M32 i spec 007).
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
            "list_leverantorer",
            "list_organisations",
            "list_rakenskapsar",
            "propose_kontoandringar",
            "propose_leverantor",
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
        assert_eq!(client.list_all_tools().await.unwrap().len(), 7);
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
    // Tiden är i UTC. Mellan 00 och 01 svensk tid är det fortfarande den 21 december i UTC.
    assert!(
        (closed_at.starts_with("2026-12-22T") || closed_at.starts_with("2026-12-21T23:"))
            && closed_at.ends_with('Z'),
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

async fn leverantorer_core(server: &Server) -> Leverantorer {
    let db = Database::open(server.data_dir.path()).await.unwrap();
    Leverantorer::new(&db, Clock::default())
}

fn konto(sort: Sort, nummer: &str) -> BetalkontoInput {
    BetalkontoInput {
        sort: Some(sort),
        nummer: nummer.to_owned(),
        ..BetalkontoInput::default()
    }
}

fn bankkonto(clearingnummer: &str, nummer: &str) -> BetalkontoInput {
    BetalkontoInput {
        clearingnummer: clearingnummer.to_owned(),
        ..konto(Sort::Bankkonto, nummer)
    }
}

fn iban(nummer: &str, bic: &str) -> BetalkontoInput {
    BetalkontoInput {
        bic: bic.to_owned(),
        ..konto(Sort::Iban, nummer)
    }
}

/// En svensk leverantör med 30 dagar, registrerad med samma funktioner som webben, med adress och
/// e-postadress. Det första betalkontot blir förvalt. Svarar med leverantörsnumret.
async fn registrera(
    core: &Leverantorer,
    user: i64,
    id: &str,
    namn: &str,
    nummer: (&str, &str),
    konton: &[BetalkontoInput],
) -> i64 {
    let org = OrganisationId::parse(id).unwrap();
    let uppgifter = Uppgifter {
        namn: namn.to_owned(),
        land: "SE".to_owned(),
        organisationsnummer: nummer.0.to_owned(),
        momsregistreringsnummer: nummer.1.to_owned(),
        adress: "Hemliga gatan 1".to_owned(),
        postnummer: "111 22".to_owned(),
        ort: "Stockholm".to_owned(),
        epost: "faktura@example.se".to_owned(),
        betalningsvillkor: "30".to_owned(),
    };
    let leverantor = core
        .register(
            UserId(user),
            &org,
            &uppgifter,
            &konton.first().cloned().unwrap_or_default(),
        )
        .await
        .unwrap()
        .leverantor;
    for konto in konton.iter().skip(1) {
        core.add_betalkonto(UserId(user), &org, leverantor.nummer, konto, false)
            .await
            .unwrap();
    }
    leverantor.nummer
}

/// Krav M27 och M31–M33: titlar, märkning, scheman och beskrivningar.
#[tokio::test]
async fn leverantor_tools_are_described() {
    let server = Server::start();
    let client = connect(&server).await;
    let base = server.url("");
    let tools = client.list_all_tools().await.unwrap();
    let tool = |name: &str| tools.iter().find(|tool| tool.name == name).unwrap().clone();

    let list = tool("list_leverantorer");
    assert_eq!(list.title.as_deref(), Some("Leverantörer"));
    let annotations = list.annotations.as_ref().unwrap();
    assert_eq!(annotations.title.as_deref(), Some("Leverantörer"));
    assert_eq!(annotations.read_only_hint, Some(true));
    assert_eq!(annotations.open_world_hint, Some(false));
    assert!(list.output_schema.is_some());
    let schema = Value::Object((*list.input_schema).clone());
    assert_eq!(
        sorted_keys(&schema["properties"]),
        ["inaktiva", "organisation_id", "sok"],
        "{schema}"
    );
    assert_eq!(schema["required"], json!(["organisation_id"]), "{schema}");
    let description = list.description.as_deref().unwrap();
    for part in [
        "propose_leverantor".to_owned(),
        "godkänns av användaren".to_owned(),
        format!("{base}/foretag/<id>/leverantorer"),
        "kontrollerade som rätt skrivna men inte mot någon annan källa".to_owned(),
    ] {
        assert!(description.contains(&part), "{part}: {description}");
    }

    let propose = tool("propose_leverantor");
    assert_eq!(propose.title.as_deref(), Some("Föreslå leverantör"));
    let annotations = propose.annotations.as_ref().unwrap();
    assert_eq!(annotations.title.as_deref(), Some("Föreslå leverantör"));
    assert_eq!(annotations.read_only_hint, Some(false));
    assert_eq!(annotations.destructive_hint, Some(false));
    assert_eq!(annotations.idempotent_hint, Some(false));
    assert_eq!(annotations.open_world_hint, Some(false));
    assert!(propose.output_schema.is_some());
    let schema = Value::Object((*propose.input_schema).clone());
    assert_eq!(
        sorted_keys(&schema["properties"]),
        [
            "adress",
            "betalkonton",
            "betalningsvillkor",
            "epost",
            "land",
            "momsregistreringsnummer",
            "motivering",
            "namn",
            "nummer",
            "organisation_id",
            "organisationsnummer",
            "ort",
            "postnummer"
        ],
        "{schema}"
    );
    assert_eq!(
        schema["required"],
        json!(["organisation_id", "motivering"]),
        "{schema}"
    );
    // Betalningsvillkoret är text i schemat (fyndet om M32).
    let betalningsvillkor = &schema["properties"]["betalningsvillkor"]["type"];
    assert!(betalningsvillkor.to_string().contains("string"), "{schema}");
    assert!(
        !betalningsvillkor.to_string().contains("integer"),
        "{schema}"
    );
    let defs = schema["$defs"].as_object().unwrap();
    let andring = defs
        .values()
        .find(|def| def["properties"]["typ"].is_object())
        .unwrap();
    assert_eq!(
        sorted_keys(&andring["properties"]),
        [
            "bic",
            "clearingnummer",
            "forvalt",
            "id",
            "nummer",
            "sort",
            "typ"
        ],
        "{schema}"
    );
    assert_eq!(andring["required"], json!(["typ"]), "{schema}");
    let typer: Vec<_> = defs.values().filter_map(|def| def.get("enum")).collect();
    assert_eq!(
        typer,
        [&json!(["lagg_till", "ta_bort", "gor_forvalt"])],
        "{schema}"
    );
    let description = propose.description.as_deref().unwrap();
    for part in [
        "Inget ändras förrän användaren har godkänt förslaget".to_owned(),
        format!("{base}/foretag/<id>/leverantorer"),
        "Sök först med list_leverantorer".to_owned(),
        "skrivs som på fakturan och gissas aldrig".to_owned(),
        "Motiveringen skrivs på svenska och säger var uppgifterna kommer från".to_owned(),
    ] {
        assert!(description.contains(&part), "{part}: {description}");
    }
    assert!(!description.contains("<issuer>"), "{description}");

    let organisations = tool("list_organisations");
    let description = organisations.description.as_deref().unwrap();
    for part in ["list_leverantorer", "propose_leverantor"] {
        assert!(description.contains(part), "{part}: {description}");
    }
}

/// Krav M27, M28 och M30: svaret, filtren, två användare och gränserna.
#[tokio::test]
async fn list_leverantorer() {
    let server = Server::start();
    let annas = session(&server).await;
    let bos = session_for(&server, 2).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let bo_id = register(&server, &bos, "556000-1116", "Bos bolag AB").await;
    let core = leverantorer_core(&server).await;
    let org = OrganisationId::parse(&id).unwrap();
    let client = connect_with(&server, &oauth_grant_for(&server, 1, "read").await.access).await;
    let bo = connect_with(&server, &oauth_grant_for(&server, 2, "read").await.access).await;
    let base = server.url("");

    // Utan leverantörer.
    let empty = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id }),
    )
    .await;
    assert_eq!(empty.is_error, Some(false), "{empty:?}");
    assert_eq!(
        text(&empty),
        format!(
            "Företaget har inga leverantörer i Maya än. Användaren registrerar dem på {base}/foretag/{id}/leverantorer, och de kan föreslås med propose_leverantor. Inga förslag väntar på godkännande."
        )
    );
    assert_eq!(
        empty.structured_content,
        Some(json!({
            "leverantorer": [], "antal_leverantorer": 0, "antal_inaktiva": 0,
            "antal_traffar": 0, "forslag_som_vantar": 0
        }))
    );

    // Den första har ett bankgiro som inte är förvalt före det förvalda i den ordning de lades
    // till, och två är inaktiva.
    let namn = |n: i64| format!("Övrig leverantör {n:02}");
    registrera(
        &core,
        1,
        &id,
        "Kontorsgrossisten AB",
        ("556677-8899", ""),
        &[
            konto(Sort::Bankgiro, "991-2346"),
            konto(Sort::Bankgiro, "5555-5551"),
        ],
    )
    .await;
    core.set_forvalt(UserId(1), &org, 1, 2).await.unwrap();
    registrera(
        &core,
        1,
        &id,
        "Ågrens Bygg AB",
        ("", "SE556677889901"),
        &[
            bankkonto("6789", "1234567"),
            iban("DE89 3704 0044 0532 0130 00", "COBADEFFXXX"),
        ],
    )
    .await;
    registrera(&core, 1, &id, "Anders Kontor", ("", ""), &[]).await;
    for n in 4..=12 {
        registrera(&core, 1, &id, &namn(n), ("", ""), &[]).await;
    }
    for n in [4, 5] {
        core.set_aktiv(UserId(1), &org, n, false).await.unwrap();
    }
    registrera(&core, 2, &bo_id, "Bos leverantör", ("", ""), &[]).await;

    // Texten och structured content, med sok som i M28.
    let result = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id, "sok": "kontor" }),
    )
    .await;
    assert_eq!(result.is_error, Some(false), "{result:?}");
    assert_eq!(
        text(&result),
        "12 leverantörer, varav 2 inaktiva, visar 2. Inga förslag väntar på godkännande.\n\
         3 Anders Kontor, Sverige, 30 dagar\n\
         1 Kontorsgrossisten AB, Sverige, 556677-8899, bankgiro 5555-5551 (förvalt), bankgiro 991-2346, 30 dagar"
    );
    let structured = result.structured_content.unwrap();
    assert_eq!(structured["antal_leverantorer"], 12);
    assert_eq!(structured["antal_inaktiva"], 2);
    assert_eq!(structured["antal_traffar"], 2);
    assert_eq!(structured["forslag_som_vantar"], 0);
    assert_eq!(
        structured["leverantorer"][1],
        json!({
            "nummer": 1, "namn": "Kontorsgrossisten AB", "land": "SE",
            "organisationsnummer": "5566778899", "momsregistreringsnummer": null,
            "personnummer": false,
            "betalkonton": [
                { "id": 2, "sort": "bankgiro", "nummer": "55555551", "forvalt": true },
                { "id": 1, "sort": "bankgiro", "nummer": "9912346", "forvalt": false }
            ],
            "fler_betalkonton": 0, "betalningsvillkor": 30, "aktiv": true
        })
    );

    // Bankkonto med clearingnummer och IBAN med BIC.
    let result = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id, "sok": "ÅGREN" }),
    )
    .await;
    assert_eq!(
        text(&result).lines().nth(1).unwrap(),
        "2 Ågrens Bygg AB, Sverige, SE556677889901, bankkonto 6789 1234567 (förvalt), IBAN DE89 3704 0044 0532 0130 00, 30 dagar"
    );
    let konton = &result.structured_content.as_ref().unwrap()["leverantorer"][0]["betalkonton"];
    assert_eq!(konton[0]["nummer"], "1234567");
    assert_eq!(konton[0]["clearingnummer"], "6789");
    assert_eq!(konton[1]["nummer"], "DE89370400440532013000");
    assert_eq!(konton[1]["bic"], "COBADEFFXXX");

    // Samma leverantörer som listan i webben, med alla filter.
    for (sok, inaktiva) in [
        ("", false),
        ("", true),
        ("övrig", false),
        ("övrig", true),
        ("5566", false),
        ("991-23", false),
        ("6789 12", false),
        ("de89", false),
        ("4", true),
        ("finns inte", true),
    ] {
        let result = call_tool(
            &client,
            "list_leverantorer",
            json!({ "organisation_id": id, "sok": sok, "inaktiva": inaktiva }),
        )
        .await;
        let web = core
            .list(
                UserId(1),
                &org,
                &Filter {
                    sok: sok.to_owned(),
                    inaktiva,
                },
            )
            .await
            .unwrap();
        let structured = result.structured_content.as_ref().unwrap();
        let shown: Vec<i64> = structured["leverantorer"]
            .as_array()
            .unwrap()
            .iter()
            .map(|leverantor| leverantor["nummer"].as_i64().unwrap())
            .collect();
        let expected: Vec<i64> = web.leverantorer.iter().map(|l| l.nummer).collect();
        assert_eq!(shown, expected, "{sok} {inaktiva}");
        assert_eq!(structured["antal_traffar"], expected.len(), "{sok}");
        assert_eq!(text(&result).lines().count(), 1 + expected.len(), "{sok}");
    }
    let all = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id, "inaktiva": true }),
    )
    .await;
    assert!(
        text(&all).starts_with("12 leverantörer, varav 2 inaktiva. Inga förslag"),
        "{all:?}"
    );
    assert!(
        text(&all).contains("4 Övrig leverantör 04, Sverige, 30 dagar, inaktiv"),
        "{all:?}"
    );
    // Adress, e-postadress och historik ingår inte.
    let whole = format!(
        "{} {}",
        text(&all),
        all.structured_content.as_ref().unwrap()
    );
    for part in [
        "Hemliga",
        "111 22",
        "Stockholm",
        "faktura@example.se",
        "adress",
        "epost",
        "historik",
        "Anna Andersson",
    ] {
        assert!(!whole.contains(part), "{part}: {whole}");
    }

    // Den andra användaren ser sitt företag, och den förstas ger samma svar som ett okänt id.
    let result = call_tool(
        &bo,
        "list_leverantorer",
        json!({ "organisation_id": bo_id }),
    )
    .await;
    assert_eq!(
        text(&result),
        "1 leverantör. Inga förslag väntar på godkännande.\n1 Bos leverantör, Sverige, 30 dagar"
    );
    for (client, id) in [
        (&bo, id.as_str()),
        (&client, bo_id.as_str()),
        (&client, "V1StGXR8_Z5jdHi6B-myT"),
        (&client, "inte ett id"),
    ] {
        let result = call_tool(
            client,
            "list_leverantorer",
            json!({ "organisation_id": id }),
        )
        .await;
        assert_eq!(result.is_error, Some(true), "{id}");
        assert!(result.structured_content.is_none(), "{id}");
        assert_eq!(text(&result), NOT_FOUND, "{id}");
    }

    // Fler än 50 leverantörer, och en med fem betalkonton.
    let mut femkonton = 0;
    for n in 13..=62 {
        let konton = [
            konto(Sort::Bankgiro, "991-2346"),
            konto(Sort::Bankgiro, "5555-5551"),
            konto(Sort::Plusgiro, "28 65 43-4"),
            bankkonto("6789", "1234567"),
            iban("DE89 3704 0044 0532 0130 00", ""),
        ];
        let konton = if n == 13 { &konton[..] } else { &[] };
        let nummer = registrera(&core, 1, &id, &namn(n), ("", ""), konton).await;
        if n == 13 {
            femkonton = nummer;
        }
    }
    let result = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id }),
    )
    .await;
    let lines: Vec<_> = text(&result).lines().collect();
    assert_eq!(
        lines[0],
        "62 leverantörer, varav 2 inaktiva, visar 50. Inga förslag väntar på godkännande."
    );
    assert_eq!(lines.len(), 1 + 50 + 2, "{lines:?}");
    assert_eq!(
        lines[51],
        "10 leverantörer till visas inte. Använd sok för att hitta dem."
    );
    assert_eq!(
        lines[52],
        "Alla betalkonton visas när sok ger en enda leverantör."
    );
    let structured = result.structured_content.as_ref().unwrap();
    assert_eq!(structured["leverantorer"].as_array().unwrap().len(), 50);
    assert_eq!(structured["antal_traffar"], 60);
    let row = structured["leverantorer"]
        .as_array()
        .unwrap()
        .iter()
        .find(|leverantor| leverantor["nummer"] == femkonton)
        .unwrap();
    assert_eq!(row["betalkonton"].as_array().unwrap().len(), KONTON_LIMIT);
    assert_eq!(row["fler_betalkonton"], 5 - KONTON_LIMIT);

    // En sökning som ger en leverantör visar alla betalkonton.
    let result = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id, "sok": namn(13) }),
    )
    .await;
    assert_eq!(text(&result).lines().count(), 2, "{result:?}");
    let row = &result.structured_content.as_ref().unwrap()["leverantorer"][0];
    assert_eq!(row["betalkonton"].as_array().unwrap().len(), 5);
    assert_eq!(row["fler_betalkonton"], 0);

    // Förslag som väntar räknas.
    let proposer = connect_with(
        &server,
        &oauth_grant_for(&server, 1, "read propose").await.access,
    )
    .await;
    let result = call_tool(
        &proposer,
        "propose_leverantor",
        json!({ "organisation_id": id, "motivering": "Från en faktura.",
                "namn": "Ny leverantör", "land": "SE" }),
    )
    .await;
    assert_eq!(result.is_error, Some(false), "{result:?}");
    let result = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id, "sok": "Anders" }),
    )
    .await;
    assert!(
        text(&result).starts_with(
            "62 leverantörer, varav 2 inaktiva, visar 1. 1 förslag väntar på godkännande."
        ),
        "{result:?}"
    );
    assert_eq!(result.structured_content.unwrap()["forslag_som_vantar"], 1);
}

/// Så många betalkonton per leverantör visar list_leverantorer, mätt i `list_leverantorer_size`.
const KONTON_LIMIT: usize = 2;

const ANNAS_NUMMER: (&str, &str) = ("811218-9876", "SE811218987601");
const ANNAS_IBAN: &str = "SE25 3000 0000 0081 1218 9876";

/// Hela svaret utan blanksteg och bindestreck, för sökning efter siffror.
fn whole(result: &rmcp::model::CallToolResult) -> String {
    serde_json::to_string(result)
        .unwrap()
        .replace([' ', '-'], "")
}

/// Krav M29 med tillägget om betalkonton: ett personnummer lämnas aldrig ut och går inte att
/// pröva fram genom sökningen.
#[tokio::test]
async fn personnummer_is_never_returned() {
    let server = Server::start();
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let org = OrganisationId::parse(&id).unwrap();
    let core = leverantorer_core(&server).await;
    let client = connect_with(&server, &oauth_grant_for(&server, 1, "read").await.access).await;
    registrera(
        &core,
        1,
        &id,
        "Anna Snickare",
        ANNAS_NUMMER,
        &[
            bankkonto("3300", "8112189876"),
            iban(ANNAS_IBAN, "NDEASESS"),
            konto(Sort::Bankgiro, "991-2346"),
        ],
    )
    .await;
    registrera(
        &core,
        1,
        &id,
        "Kontorsgrossisten AB",
        ("556677-8899", "SE556677889901"),
        &[],
    )
    .await;

    let list = |sok: &str| {
        let (client, id, sok) = (&client, &id, sok.to_owned());
        async move {
            call_tool(
                client,
                "list_leverantorer",
                json!({ "organisation_id": id, "sok": sok }),
            )
            .await
        }
    };
    for sok in ["", "Anna"] {
        let result = list(sok).await;
        let answer = whole(&result);
        assert!(!answer.contains("8112189876"), "{answer}");
        assert!(!answer.contains("811218"), "{answer}");
    }
    let result = list("Anna").await;
    assert_eq!(
        text(&result).lines().nth(1).unwrap(),
        "1 Anna Snickare, Sverige, personnummer visas inte, bankkonto personnummer visas inte (förvalt), IBAN personnummer visas inte, bankgiro 991-2346, 30 dagar"
    );
    let anna = &result.structured_content.as_ref().unwrap()["leverantorer"][0];
    assert_eq!(anna["organisationsnummer"], Value::Null);
    assert_eq!(anna["momsregistreringsnummer"], Value::Null);
    assert_eq!(anna["personnummer"], true);
    for (plats, sort) in ["bankkonto", "iban"].into_iter().enumerate() {
        assert_eq!(anna["betalkonton"][plats]["sort"], sort);
        assert_eq!(anna["betalkonton"][plats]["nummer"], Value::Null);
        assert_eq!(anna["betalkonton"][plats]["personnummer"], true);
    }
    assert_eq!(anna["betalkonton"][2]["nummer"], "9912346");
    assert_eq!(anna["betalkonton"][2]["personnummer"], Value::Null);

    // Sökningen träffar inte, men den som webben använder gör det.
    for sok in [
        "811218-9876",
        "8112189876",
        "811218",
        "8",
        "SE811218987601",
        "SE811218",
        "3300 8112189876",
        "3300",
        ANNAS_IBAN,
        "SE25 3000",
        "SE25",
    ] {
        let result = list(sok).await;
        assert_eq!(result.is_error, Some(false), "{sok}");
        assert_eq!(
            result.structured_content.as_ref().unwrap()["antal_traffar"],
            0,
            "{sok}"
        );
        assert_eq!(
            text(&result),
            "2 leverantörer, visar 0. Inga förslag väntar på godkännande.",
            "{sok}"
        );
        let web = core
            .list(
                UserId(1),
                &org,
                &Filter {
                    sok: sok.to_owned(),
                    ..Filter::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(web.leverantorer[0].namn, "Anna Snickare", "{sok}");
    }
    // Resten av hennes uppgifter går att söka på.
    for sok in ["991-2346", "snick", "1"] {
        let result = list(sok).await;
        assert_eq!(
            result.structured_content.unwrap()["leverantorer"][0]["namn"],
            "Anna Snickare",
            "{sok}"
        );
    }
    // Fel typ upprepar inte värdet.
    let result = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id, "sok": 8_112_189_876_i64 }),
    )
    .await;
    assert_eq!(result.is_error, Some(true), "{result:?}");
    assert!(!whole(&result).contains("8112189876"), "{result:?}");

    // Ett företag visas som vanligt.
    let result = list("556677").await;
    assert_eq!(
        text(&result).lines().nth(1).unwrap(),
        "2 Kontorsgrossisten AB, Sverige, 556677-8899, SE556677889901, 30 dagar"
    );
    let row = &result.structured_content.as_ref().unwrap()["leverantorer"][0];
    assert_eq!(row["organisationsnummer"], "5566778899");
    assert_eq!(row["momsregistreringsnummer"], "SE556677889901");
    assert_eq!(row["personnummer"], false);

    // Samma tio siffror hos en annan bank är inte ett personnummer.
    registrera(
        &core,
        1,
        &id,
        "Annan bank AB",
        ("", ""),
        &[bankkonto("6789", "8112189876")],
    )
    .await;
    let result = list("6789 81").await;
    assert_eq!(
        text(&result).lines().nth(1).unwrap(),
        "3 Annan bank AB, Sverige, bankkonto 6789 8112189876 (förvalt), 30 dagar"
    );
    let row = &result.structured_content.as_ref().unwrap()["leverantorer"][0];
    assert_eq!(row["betalkonton"][0]["nummer"], "8112189876");
    assert_eq!(row["betalkonton"][0]["personnummer"], Value::Null);
}

/// Siffrorna med en kontrollsiffra enligt Luhn sist.
fn med_kontrollsiffra(siffror: &str) -> String {
    let summa: u32 = siffror
        .bytes()
        .rev()
        .enumerate()
        .map(|(plats, byte)| {
            let siffra = u32::from(byte - b'0') * if plats % 2 == 0 { 2 } else { 1 };
            siffra / 10 + siffra % 10
        })
        .sum();
    format!("{siffror}{}", (10 - summa % 10) % 10)
}

/// Ett svenskt IBAN med rätt kontrollsiffror för de 20 siffrorna.
fn svenskt_iban(siffror: &str) -> String {
    // SE00 sist, med S = 28 och E = 14.
    let rest = format!("{siffror}281400")
        .bytes()
        .fold(0, |rest, byte| (rest * 10 + u32::from(byte - b'0')) % 97);
    format!("SE{:02}{siffror}", 98 - rest)
}

/// Risk R5 och krav M30: 50 leverantörer med alla fält och fem betalkonton. Svaret med ett annat
/// antal betalkonton byggs ur svaren för en leverantör i taget, som har alla fem.
#[tokio::test]
async fn list_leverantorer_size() {
    let server = Server::start();
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let core = leverantorer_core(&server).await;
    let client = connect_with(&server, &oauth_grant_for(&server, 1, "read").await.access).await;
    // Namn på 25 tecken. De längsta sorterna först, så att de är med i svaret.
    let namn = |n: usize| format!("Leverantör Exemplar {n:02} AB");
    for n in 1..=50 {
        assert_eq!(namn(n).chars().count(), 25);
        let organisationsnummer = med_kontrollsiffra(&format!("5566{n:05}"));
        let konton = [
            iban(&svenskt_iban(&format!("5000000005{n:010}")), "ESSESESSXXX"),
            bankkonto("6789", &format!("1234567{n:03}")),
            konto(Sort::Bankgiro, &med_kontrollsiffra(&format!("55555{n:02}"))),
            konto(Sort::Plusgiro, &med_kontrollsiffra(&format!("44444{n:02}"))),
            konto(Sort::Bankgiro, &med_kontrollsiffra(&format!("57777{n:02}"))),
        ];
        registrera(
            &core,
            1,
            &id,
            &namn(n),
            (&organisationsnummer, &format!("SE{organisationsnummer}01")),
            &konton,
        )
        .await;
    }

    let all = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id }),
    )
    .await;
    let mut full = Vec::new();
    for n in 1..=50 {
        let one = call_tool(
            &client,
            "list_leverantorer",
            json!({ "organisation_id": id, "sok": namn(n) }),
        )
        .await;
        full.push((
            text(&one).lines().nth(1).unwrap().to_owned(),
            one.structured_content.unwrap()["leverantorer"][0].clone(),
        ));
    }
    let answer = |antal: usize| {
        let mut lines = vec!["50 leverantörer. Inga förslag väntar på godkännande.".to_owned()];
        let mut leverantorer = Vec::new();
        for (line, leverantor) in &full {
            // Nummer och namn, land, två nummer, fem betalkonton och betalningsvillkoret.
            let mut parts: Vec<_> = line.split(", ").map(str::to_owned).collect();
            assert_eq!(parts.len(), 10, "{line}");
            let mut leverantor = leverantor.clone();
            if antal < 5 {
                parts.splice(
                    4 + antal..9,
                    [match 5 - antal {
                        1 => "1 betalkonto till".to_owned(),
                        fler => format!("{fler} betalkonton till"),
                    }],
                );
                leverantor["betalkonton"]
                    .as_array_mut()
                    .unwrap()
                    .truncate(antal);
                leverantor["fler_betalkonton"] = json!(5 - antal);
            }
            lines.push(parts.join(", "));
            leverantorer.push(leverantor);
        }
        if antal < 5 {
            lines.push("Alla betalkonton visas när sok ger en enda leverantör.".to_owned());
        }
        let structured = json!({
            "leverantorer": leverantorer, "antal_leverantorer": 50, "antal_inaktiva": 0,
            "antal_traffar": 50, "forslag_som_vantar": 0
        });
        (lines.join("\n"), structured)
    };
    let mut tokens = Vec::new();
    for antal in 1..=5 {
        let (text, structured) = answer(antal);
        let text_chars = text.chars().count();
        let json_chars = structured.to_string().chars().count();
        tokens.push((text_chars + json_chars).div_ceil(3));
        println!(
            "50 leverantörer, {antal} betalkonton: text {text_chars} tecken, structured content \
             {json_chars} tecken, omkring {} tokens (tecken / 3)",
            tokens[antal - 1]
        );
    }

    // Det riktiga svaret är det byggda med gränsen, och har alla leverantörer.
    let (expected_text, expected) = answer(KONTON_LIMIT);
    assert_eq!(text(&all), expected_text);
    assert_eq!(all.structured_content, Some(expected));
    for leverantor in all.structured_content.unwrap()["leverantorer"]
        .as_array()
        .unwrap()
    {
        assert_eq!(leverantor["betalkonton"][0]["forvalt"], true);
    }
    assert!(tokens[KONTON_LIMIT - 1] < 10_000, "{tokens:?}");
    assert!(tokens[KONTON_LIMIT] >= 10_000, "{tokens:?}");
}

/// Krav M32, M33 och M36: ett giltigt förslag sparas med avsändaren, och registret är oförändrat.
#[tokio::test]
async fn propose_leverantor_saves() {
    let server = Server::start();
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let core = leverantorer_core(&server).await;
    let org = OrganisationId::parse(&id).unwrap();
    let tokens = oauth_grant_for(&server, 1, "read propose").await;
    let client = connect_with(&server, &tokens.access).await;
    let base = server.url("");
    registrera(
        &core,
        1,
        &id,
        "Kontorsgrossisten AB",
        ("556677-8899", ""),
        &[
            konto(Sort::Bankgiro, "991-2346"),
            konto(Sort::Plusgiro, "28 65 43-4"),
        ],
    )
    .await;
    let before = core.leverantor(UserId(1), &org, 1).await.unwrap();
    let propose = |mut arguments: Value| {
        arguments["organisation_id"] = json!(id);
        arguments["motivering"] = json!("Uppgifterna står på faktura 1042.");
        let client = &client;
        async move { call_tool(client, "propose_leverantor", arguments).await }
    };
    // Raderna i förslaget: uppgiften, före och efter.
    let rows = async |forslag: i64| {
        org_scalar(
            &server,
            &id,
            &format!(
                "SELECT group_concat(rad, '|') FROM (SELECT falt || ' ' || coalesce(fore, '-') || ' ' || coalesce(efter, '-') AS rad FROM leverantorforslag_falt WHERE forslag_id = {forslag} ORDER BY ordning)"
            ),
        )
        .await
    };

    // En ny leverantör, med ett bankkonto och ett IBAN.
    let result = propose(json!({
        "namn": "Ågrens Bygg AB", "land": "SE", "momsregistreringsnummer": "SE 556000-1116 01",
        "betalningsvillkor": 30,
        "betalkonton": [
            { "typ": "lagg_till", "sort": "bankkonto", "clearingnummer": "6789", "nummer": "123 456-7" },
            { "typ": "lagg_till", "sort": "iban", "nummer": "DE89 3704 0044 0532 0130 00",
              "bic": "COBADEFFXXX", "forvalt": true }
        ]
    }))
    .await;
    assert_eq!(result.is_error, Some(false), "{result:?}");
    let url = format!("{base}/foretag/{id}/leverantorer#forslag-1");
    assert_eq!(
        text(&result),
        format!(
            "Förslaget är sparat och väntar på godkännande. Inget i leverantörsregistret har ändrats. Användaren godkänner eller avvisar det på {url}."
        )
    );
    assert_eq!(
        result.structured_content,
        Some(json!({ "id": 1, "status": "vantar", "url": url }))
    );
    assert_eq!(
        org_scalar(
            &server,
            &id,
            "SELECT grant_id || ' ' || client_id || ' ' || client_name || ' ' || user_id || ' ' || status || ' ' || typ FROM leverantorforslag"
        )
        .await,
        json!(format!(
            "{} {} Claude Code 1 vantar registrera",
            tokens.grant_id, tokens.client_id
        ))
    );
    assert_eq!(
        rows(1).await,
        json!(
            "namn - Ågrens Bygg AB|land - SE|momsregistreringsnummer - SE556000111601|betalningsvillkor - 30|betalkonto_tillagt - DE89370400440532013000|betalkonto_tillagt - 1234567"
        )
    );
    assert_eq!(
        org_scalar(
            &server,
            &id,
            "SELECT group_concat(efter_sort || ' ' || coalesce(efter_clearingnummer, '-') || ' ' || coalesce(efter_bic, '-') || ' ' || forvalt, '|') FROM leverantorforslag_falt WHERE falt = 'betalkonto_tillagt'"
        )
        .await,
        json!("iban - COBADEFFXXX 1|bankkonto 6789 - 0")
    );

    // En ändring har bara det som skickas. En tom sträng tömmer, null ändrar inget.
    let result = propose(json!({
        "nummer": 1, "namn": null, "ort": "Göteborg", "epost": "", "betalningsvillkor": ""
    }))
    .await;
    assert_eq!(result.is_error, Some(false), "{result:?}");
    assert_eq!(
        rows(2).await,
        json!("ort Stockholm Göteborg|epost faktura@example.se -|betalningsvillkor 30 -")
    );
    for (forslag, dagar) in [(3, json!("20")), (4, json!(20))] {
        let result = propose(json!({ "nummer": 1, "betalningsvillkor": dagar })).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        assert_eq!(rows(forslag).await, json!("betalningsvillkor 30 20"));
    }

    // Lägg till, gör till förvalt och ta bort i samma förslag.
    let result = propose(json!({
        "nummer": 1,
        "betalkonton": [
            { "typ": "ta_bort", "id": 1 },
            { "typ": "gor_forvalt", "id": 2 },
            { "typ": "lagg_till", "sort": "bankgiro", "nummer": "5555-5551" }
        ]
    }))
    .await;
    assert_eq!(result.is_error, Some(false), "{result:?}");
    assert_eq!(
        rows(5).await,
        json!(
            "betalkonto_tillagt - 55555551|betalkonto_forvalt 9912346 2865434|betalkonto_borttaget 9912346 -"
        )
    );

    // Registret är oförändrat, och förslagen går att godkänna i webben.
    assert_eq!(core.leverantor(UserId(1), &org, 1).await.unwrap(), before);
    assert_eq!(org_count(&server, &id, "leverantor").await, 1);
    let db = Database::open(server.data_dir.path()).await.unwrap();
    let forslagen = Forslag::new(&db, Clock::default());
    for forslag in [1, 5] {
        forslagen.approve(UserId(1), &org, forslag).await.unwrap();
    }

    // Ett okänt företag.
    let result = call_tool(
        &client,
        "propose_leverantor",
        json!({ "organisation_id": "V1StGXR8_Z5jdHi6B-myT", "motivering": "Ny.",
                "namn": "Ny", "land": "SE" }),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    assert_eq!(text(&result), NOT_FOUND);
}

/// Krav M34 och G13: ett ogiltigt förslag ger en rad per fel och sparas inte.
#[tokio::test]
async fn propose_leverantor_rejects() {
    let server = Server::start();
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let core = leverantorer_core(&server).await;
    let client = connect_with(
        &server,
        &oauth_grant_for(&server, 1, "read propose").await.access,
    )
    .await;
    registrera(
        &core,
        1,
        &id,
        "Kontorsgrossisten AB",
        ("556677-8899", "SE556677889901"),
        &[
            konto(Sort::Bankgiro, "991-2346"),
            konto(Sort::Bankgiro, "5555-5551"),
        ],
    )
    .await;
    let propose = |mut arguments: Value| {
        arguments["organisation_id"] = json!(id);
        if arguments.get("motivering").is_none() {
            arguments["motivering"] = json!("Från en faktura.");
        }
        let client = &client;
        async move {
            let result = call_tool(client, "propose_leverantor", arguments).await;
            assert_eq!(result.is_error, Some(true), "{result:?}");
            assert!(result.structured_content.is_none(), "{result:?}");
            text(&result).to_owned()
        }
    };
    let ny = |uppgifter: Value| {
        let mut arguments = json!({ "namn": "Ny leverantör", "land": "SE" });
        for (key, value) in uppgifter.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        arguments
    };
    let ett_konto = |konto: Value| ny(json!({ "betalkonton": [konto] }));
    let long = |antal: usize| "x".repeat(antal);
    let lagg_till =
        |sort: &str, nummer: &str| json!({ "typ": "lagg_till", "sort": sort, "nummer": nummer });

    let cases: Vec<(Value, &str)> = vec![
        // Uppgifterna.
        (
            json!({}),
            "Namn: Skriv leverantörens namn.\nLand: Välj ett land i listan.",
        ),
        (
            ny(json!({ "namn": long(201) })),
            "Namn: Namnet får vara högst 200 tecken.",
        ),
        (
            ny(json!({ "namn": "Två\nrader" })),
            "Namn: Namnet får inte ha radbrytningar eller andra styrtecken.",
        ),
        (
            ny(json!({ "land": "Sverige" })),
            "Land: Välj ett land i listan.",
        ),
        (
            ny(json!({ "organisationsnummer": "5566" })),
            "Organisationsnummer: Organisationsnumret ska ha tio siffror.",
        ),
        (
            ny(json!({ "organisationsnummer": "556677-8898" })),
            "Organisationsnummer: Organisationsnumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        (
            ny(json!({ "land": "NO", "organisationsnummer": long(31) })),
            "Organisationsnummer: Organisationsnumret får vara högst 30 tecken.",
        ),
        (
            ny(json!({ "land": "NO", "organisationsnummer": "1\n2" })),
            "Organisationsnummer: Organisationsnumret får inte ha radbrytningar eller andra styrtecken.",
        ),
        (
            ny(json!({ "organisationsnummer": "556677-8899" })),
            "Organisationsnummer: leverantör 1 Kontorsgrossisten AB har redan numret. Föreslå en ändring av den i stället.",
        ),
        (
            ny(json!({ "momsregistreringsnummer": "DE123456789" })),
            "Momsregistreringsnummer: Momsregistreringsnumret ska börja med SE.",
        ),
        (
            ny(json!({ "land": "GB", "momsregistreringsnummer": "DE123456789" })),
            "Momsregistreringsnummer: Momsregistreringsnumret ska börja med GB eller XI.",
        ),
        (
            ny(json!({ "momsregistreringsnummer": "SE5566" })),
            "Momsregistreringsnummer: Ett svenskt momsregistreringsnummer är SE följt av tolv siffror och slutar på 01.",
        ),
        (
            ny(json!({ "momsregistreringsnummer": "SE556677889801" })),
            "Momsregistreringsnummer: Momsregistreringsnumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        (
            ny(json!({ "land": "GR", "momsregistreringsnummer": "EL1" })),
            "Momsregistreringsnummer: Momsregistreringsnumret ska ha 2–13 bokstäver och siffror efter EL.",
        ),
        // Numret som leverantören redan har prövas mot det nya landet, och tvärtom.
        (
            json!({ "nummer": 1, "land": "DE" }),
            "Momsregistreringsnummer: Momsregistreringsnumret ska börja med DE.",
        ),
        (
            json!({ "nummer": 1, "momsregistreringsnummer": "DE123456789" }),
            "Momsregistreringsnummer: Momsregistreringsnumret ska börja med SE.",
        ),
        (
            ny(json!({ "adress": long(201), "postnummer": long(21), "ort": long(101) })),
            "Adress: Adressen får vara högst 200 tecken.\nPostnummer: Postnumret får vara högst 20 tecken.\nOrt: Orten får vara högst 100 tecken.",
        ),
        (
            ny(json!({ "adress": "a\tb", "postnummer": "1\n2", "ort": "a\nb" })),
            "Adress: Adressen får inte ha andra styrtecken än radbrytningar.\nPostnummer: Postnumret får inte ha radbrytningar eller andra styrtecken.\nOrt: Orten får inte ha radbrytningar eller andra styrtecken.",
        ),
        (
            ny(json!({ "epost": "faktura", "betalningsvillkor": 366 })),
            "E-postadress: Skriv en e-postadress, till exempel anna@example.se.\nBetalningsvillkor: Betalningsvillkoret ska vara 0–365 dagar.",
        ),
        // Betalkontona.
        (
            ett_konto(lagg_till("bankgiro", "991-2345")),
            "Bankgiro: Bankgironumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        (
            ett_konto(lagg_till("bankgiro", "99")),
            "Bankgiro: Bankgironumret ska ha sju eller åtta siffror.",
        ),
        (
            ett_konto(lagg_till("plusgiro", "28 65 43-5")),
            "Plusgiro: Plusgironumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        (
            ett_konto(lagg_till("plusgiro", "1")),
            "Plusgiro: Plusgironumret ska ha två till åtta siffror.",
        ),
        (
            ett_konto(lagg_till("bankkonto", "1234567")),
            "Bankkonto: Skriv clearingnumret.",
        ),
        (
            ett_konto(
                json!({ "typ": "lagg_till", "sort": "bankkonto", "nummer": "1", "clearingnummer": "12" }),
            ),
            "Bankkonto: Bankkontonumret ska ha 2–10 siffror.\nBankkonto: Clearingnumret ska ha fyra siffror, eller fem om det börjar på 8.",
        ),
        (
            ett_konto(
                json!({ "typ": "lagg_till", "sort": "bankgiro", "nummer": "991-2346", "clearingnummer": "6789", "bic": "COBADEFF" }),
            ),
            "Bankgiro: Clearingnummer hör bara till bankkonto.\nBankgiro: BIC hör bara till IBAN.",
        ),
        (
            ett_konto(lagg_till("iban", "123")),
            "IBAN: IBAN ska börja med två bokstäver och ha högst 34 tecken.",
        ),
        (
            ett_konto(lagg_till("iban", "SE2530000000")),
            "IBAN: Ett svenskt IBAN har 24 tecken.",
        ),
        (
            ett_konto(
                json!({ "typ": "lagg_till", "sort": "iban", "nummer": "DE89 3704 0044 0532 0130 01", "bic": "X" }),
            ),
            "IBAN: IBAN stämmer inte. Kontrollera siffrorna mot fakturan.\nIBAN: BIC ska ha 8 eller 11 bokstäver och siffror.",
        ),
        (
            ett_konto(json!({ "typ": "lagg_till", "nummer": "991-2346" })),
            "Betalkonto: Välj sort för betalkontot.",
        ),
        (
            ett_konto(lagg_till("bankgiro", "")),
            "Bankgiro: Skriv numret.",
        ),
        (
            json!({ "nummer": 1, "betalkonton": [lagg_till("bankgiro", "9912346")] }),
            "Bankgiro: Leverantören har redan det betalkontot.",
        ),
        (
            json!({ "nummer": 1, "betalkonton": [{ "typ": "ta_bort", "id": 99 }] }),
            "Betalkontot finns inte på leverantören.",
        ),
        (
            json!({ "nummer": 1, "betalkonton": [{ "typ": "gor_forvalt" }] }),
            "Betalkontot finns inte på leverantören.",
        ),
        (
            json!({ "nummer": 1, "betalkonton": [{ "typ": "ta_bort", "id": 1 }] }),
            "Betalkonto: det förvalda kontot kan bara tas bort om ett annat görs till förvalt i samma förslag.",
        ),
        (
            json!({ "nummer": 1, "betalkonton": [
                { "typ": "gor_forvalt", "id": 2 },
                { "typ": "lagg_till", "sort": "plusgiro", "nummer": "2865434", "forvalt": true }
            ] }),
            "Betalkonto: bara ett konto kan vara förvalt.",
        ),
        (
            ett_konto(json!({ "typ": "ta_bort", "id": 1 })),
            "Betalkonto: ta_bort och gor_forvalt kräver nummer på en leverantör som finns.",
        ),
        // Hela förslaget.
        (ny(json!({ "motivering": " " })), "Motiveringen saknas."),
        (
            ny(json!({ "motivering": "å".repeat(2001) })),
            "Motiveringen är längre än 2 000 tecken.",
        ),
        (
            json!({ "nummer": 7, "ort": "Malmö" }),
            "Leverantör 7 finns inte.",
        ),
        (json!({ "nummer": 1 }), "Förslaget ändrar inget."),
        (
            json!({ "nummer": 1, "namn": "Kontorsgrossisten AB", "organisationsnummer": "5566778899" }),
            "Förslaget ändrar inget.",
        ),
    ];
    for (arguments, rows) in cases {
        assert_eq!(
            propose(arguments.clone()).await,
            format!("Förslaget är inte sparat.\n{rows}"),
            "{arguments}"
        );
    }

    // Högst 20 rader, och sedan hur många till.
    let konton: Vec<Value> = (0..25).map(|_| lagg_till("bankgiro", "1")).collect();
    let answer = propose(ny(json!({ "betalkonton": konton }))).await;
    assert_eq!(answer.lines().count(), 22, "{answer}");
    assert_eq!(answer.lines().last(), Some("och 5 till."));

    // Det som inte följer schemat nekas utan att värdet upprepas.
    for arguments in [
        ny(json!({ "organisationsnummer": 8_112_189_876_i64 })),
        ny(json!({ "nummer": "811218-9876" })),
        ny(json!({ "betalningsvillkor": [8_112_189_876_i64] })),
        ett_konto(json!({ "typ": "811218-9876" })),
        ett_konto(json!({ "typ": "ta_bort", "id": "811218-9876" })),
        ett_konto(json!({ "typ": "lagg_till", "sort": "bankkonto", "nummer": 8_112_189_876_i64 })),
    ] {
        let answer = propose(arguments.clone()).await;
        assert!(
            answer.starts_with("failed to deserialize parameters: "),
            "{arguments}: {answer}"
        );
        assert!(answer.contains(", expected "), "{arguments}: {answer}");
        assert!(!answer.contains("811218"), "{arguments}: {answer}");
    }
    assert_eq!(org_count(&server, &id, "leverantorforslag").await, 0);
    assert_eq!(org_count(&server, &id, "leverantorforslag_falt").await, 0);

    // Med 20 förslag som väntar.
    for n in 0..20 {
        let result = call_tool(
            &client,
            "propose_leverantor",
            json!({ "organisation_id": id, "motivering": "Från en faktura.",
                    "namn": format!("Leverantör {n}"), "land": "SE" }),
        )
        .await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
    }
    assert_eq!(
        propose(ny(json!({}))).await,
        "Förslaget är inte sparat.\nFöretaget har redan 20 förslag som väntar. Användaren behöver godkänna eller avvisa dem först."
    );
    assert_eq!(org_count(&server, &id, "leverantorforslag").await, 20);
}

/// Krav M36 och risk R7: propose_leverantor kräver `propose`, i bearer och i toolet.
#[tokio::test]
async fn propose_leverantor_needs_scope() {
    let server = Server::start();
    let cookie = session(&server).await;
    let id = register(&server, &cookie, "556677-8899", "Exempelbolaget AB").await;
    let read = oauth_grant_for(&server, 1, "read").await.access;
    // En tillgång som den från steg 6, utan ett nytt godkännande.
    let propose = oauth_grant_for(&server, 1, "read propose").await.access;
    let base = server.url("");
    let arguments = json!({
        "organisation_id": id, "motivering": "Från en faktura.", "namn": "Ny AB", "land": "SE"
    });
    let request = |n: i64, name: &str, arguments: &Value| {
        json!({
            "jsonrpc": "2.0", "id": n, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        })
    };

    let session = mcp_session(&server, &read).await;
    let response = in_session(&server, &session, &read)
        .json(&request(2, "propose_leverantor", &arguments))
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
        .json(&request(
            3,
            "list_leverantorer",
            &json!({ "organisation_id": id }),
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 3);
    assert_eq!(message["result"]["isError"], false, "{message}");

    // Med name två gånger sparas inget, vilket som än står sist.
    for (n, first, last, status) in [
        (4, "propose_leverantor", "list_leverantorer", StatusCode::OK),
        (
            5,
            "list_leverantorer",
            "propose_leverantor",
            StatusCode::FORBIDDEN,
        ),
    ] {
        let body = format!(
            r#"{{"jsonrpc":"2.0","id":{n},"method":"tools/call","params":{{"name":"{first}","name":"{last}","arguments":{arguments}}}}}"#
        );
        let response = in_session(&server, &session, &read)
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status, "{first}, {last}");
        if status == StatusCode::OK {
            let message = message_with_id(&response.text().await.unwrap(), n);
            assert_eq!(message["error"]["code"], -32602, "{message}");
        }
    }
    assert_eq!(org_count(&server, &id, "leverantorforslag").await, 0);

    let session = mcp_session(&server, &propose).await;
    let response = in_session(&server, &session, &propose)
        .json(&request(6, "propose_leverantor", &arguments))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let message = message_with_id(&response.text().await.unwrap(), 6);
    assert_eq!(
        message["result"]["structuredContent"]["status"], "vantar",
        "{message}"
    );
    assert_eq!(org_count(&server, &id, "leverantorforslag").await, 1);
}

/// Krav M35: ett svar upprepar aldrig ett personnummer och säger inte om det finns.
#[tokio::test]
async fn propose_leverantor_personnummer() {
    let server = Server::start();
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let core = leverantorer_core(&server).await;
    let client = connect_with(
        &server,
        &oauth_grant_for(&server, 1, "read propose").await.access,
    )
    .await;
    registrera(
        &core,
        1,
        &id,
        "Anna Snickare",
        ANNAS_NUMMER,
        &[bankkonto("3300", "8112189876")],
    )
    .await;
    let propose = |mut arguments: Value| {
        arguments["organisation_id"] = json!(id);
        arguments["motivering"] = json!("Från en faktura.");
        let client = &client;
        async move { call_tool(client, "propose_leverantor", arguments).await }
    };
    let konto = |nummer: &str| json!([{ "typ": "lagg_till", "sort": "bankkonto", "clearingnummer": "3300", "nummer": nummer }]);

    // Hennes nummer på en ny leverantör och på henne själv, och ett nummer som inte finns.
    let mut answers = Vec::new();
    for (n, arguments) in [
        json!({ "namn": "Ny", "land": "SE", "organisationsnummer": "811218-9876" }),
        json!({ "nummer": 1, "organisationsnummer": "811218-9876" }),
        json!({ "nummer": 1, "momsregistreringsnummer": "SE811218987601" }),
        json!({ "nummer": 1, "betalkonton": konto("8112189876") }),
        json!({ "namn": "Ny", "land": "SE", "organisationsnummer": "640823-3234" }),
        json!({ "nummer": 1, "organisationsnummer": "640823-3234" }),
        json!({ "nummer": 1, "momsregistreringsnummer": "SE640823323401" }),
        json!({ "nummer": 1, "betalkonton": konto("6408233234") }),
    ]
    .into_iter()
    .enumerate()
    {
        let result = propose(arguments.clone()).await;
        assert_eq!(result.is_error, Some(false), "{arguments}: {result:?}");
        let answer = whole(&result);
        for siffror in ["811218", "640823"] {
            assert!(!answer.contains(siffror), "{arguments}: {answer}");
        }
        // Bara id:t och adressen skiljer.
        answers.push(
            serde_json::to_string(&result)
                .unwrap()
                .replace(&format!("forslag-{}", n + 1), "forslag-N")
                .replace(&format!("\"id\":{}", n + 1), "\"id\":N"),
        );
    }
    for answer in &answers {
        assert_eq!(answer, &answers[0]);
    }

    // Ett fel om ett annat fält i samma förslag, för ett nummer som finns och ett som inte gör det.
    let mut errors = Vec::new();
    for nummer in ["811218-9876", "640823-3234"] {
        let result = propose(json!({
            "namn": "Ny", "land": "SE", "organisationsnummer": nummer,
            "momsregistreringsnummer": format!("SE{}01", nummer.replace('-', "")),
            "epost": "fel", "betalkonton": konto(nummer)
        }))
        .await;
        assert_eq!(result.is_error, Some(true), "{result:?}");
        assert_eq!(
            text(&result),
            "Förslaget är inte sparat.\nE-postadress: Skriv en e-postadress, till exempel anna@example.se."
        );
        errors.push(serde_json::to_string(&result).unwrap());
    }
    assert_eq!(errors[0], errors[1]);
}

/// Krav H8 och G16: loggen har id:n och typen men aldrig innehållet, inte ens på nivån trace.
#[tokio::test]
async fn propose_leverantor_is_logged() {
    let mut server = Server::start_in(tempfile::tempdir().unwrap(), &["--log-level", "trace"]);
    let annas = session(&server).await;
    let id = register(&server, &annas, "556677-8899", "Exempelbolaget AB").await;
    let core = leverantorer_core(&server).await;
    registrera(
        &core,
        1,
        &id,
        "Registrerad Mnbvcx",
        ANNAS_NUMMER,
        &[konto(Sort::Bankgiro, "991-2346")],
    )
    .await;
    let tokens = oauth_grant_for(&server, 1, "read propose").await;
    let client = connect_with(&server, &tokens.access).await;
    let arguments = |epost: &str| {
        json!({
            "organisation_id": id,
            "motivering": "Hemlig motivering Zyxwvut.",
            "namn": "Namnet Qwertzu AB",
            "land": "SE",
            "organisationsnummer": "640823-3234",
            "momsregistreringsnummer": "SE640823323401",
            "adress": "Gatan Asdfghj 1",
            "postnummer": "987 65",
            "ort": "Orten Poiuyt",
            "epost": epost,
            "betalkonton": [{ "typ": "lagg_till", "sort": "bankgiro", "nummer": "5555-5551" }]
        })
    };
    let result = call_tool(
        &client,
        "propose_leverantor",
        arguments("lkjhgf@example.se"),
    )
    .await;
    assert_eq!(result.is_error, Some(false), "{result:?}");
    // Ett nekat förslag, ett anrop som inte följer schemat och en läsning.
    let result = call_tool(&client, "propose_leverantor", arguments("lkjhgf")).await;
    assert_eq!(result.is_error, Some(true), "{result:?}");
    let mut wrong = arguments("lkjhgf@example.se");
    wrong["organisationsnummer"] = json!(6_408_233_234_i64);
    let result = call_tool(&client, "propose_leverantor", wrong).await;
    assert_eq!(result.is_error, Some(true), "{result:?}");
    let result = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": id, "sok": "Mnbvcx" }),
    )
    .await;
    assert!(text(&result).contains("Registrerad Mnbvcx"), "{result:?}");

    let line = server.wait_for_log("typ=\"forslag_skapat\"");
    for part in [
        "user_id=1".to_owned(),
        format!("organisation_id={id}"),
        "forslag_id=1".to_owned(),
        format!("grant_id={}", tokens.grant_id),
    ] {
        assert!(line.contains(&part), "{part}: {line}");
    }
    server.wait_for_log("tool=list_leverantorer");
    let log = server.log();
    // Nivån trace gäller, och rmcp loggar metodens namn.
    assert!(log.contains("TRACE"), "ingen rad på nivån trace");
    assert!(log.contains("received request"), "rmcp loggar inget");
    for secret in [
        "Hemlig motivering",
        "Zyxwvut",
        "Qwertzu",
        "640823",
        "6408233234",
        "Asdfghj",
        "987 65",
        "Poiuyt",
        "lkjhgf",
        "5555-5551",
        "55555551",
        "Mnbvcx",
        "811218",
        "9912346",
        "991-2346",
    ] {
        let lines: Vec<_> = log.lines().filter(|line| line.contains(secret)).collect();
        assert!(lines.is_empty(), "{secret}: {lines:#?}");
    }
    println!("{line}");
}

/// Punkt 10 i acceptanstestet med klienten i testet i stället för Claude Code: webben visar Anna
/// Snickares nummer, och `list_leverantorer` ger leverantörerna och betalkontot utan personnumret.
#[tokio::test]
async fn acceptance_10() {
    let mut server = Server::start();
    let token = session(&server).await;
    let id = register(&server, &token, "556677-8899", "Exempelbolaget AB").await;
    let path = format!("/foretag/{id}/leverantorer");
    for (nummer, fields) in [
        [
            ("namn", "Kontorsgrossisten AB"),
            ("land", "SE"),
            ("organisationsnummer", "556677-8899"),
            ("momsregistreringsnummer", "se 556677-8899 01"),
            ("sort", "bankgiro"),
            ("nummer", "5555-5551"),
        ],
        [
            ("namn", "Anna Snickare"),
            ("land", "SE"),
            ("organisationsnummer", ANNAS_NUMMER.0),
            ("momsregistreringsnummer", ANNAS_NUMMER.1),
            ("sort", ""),
            ("nummer", ""),
        ],
    ]
    .iter()
    .enumerate()
    {
        let response = common::client_with(Some(&token))
            .post(server.url(&format!("{path}/ny")))
            .header(header::ORIGIN, server.url(""))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(
                url::form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(fields)
                    .finish(),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            response.headers()[header::LOCATION].to_str().unwrap(),
            format!("{path}/{}", nummer + 1)
        );
    }
    let sida = common::client_with(Some(&token))
        .get(server.url(&format!("{path}/2")))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    for nummer in [ANNAS_NUMMER.0, ANNAS_NUMMER.1] {
        assert!(sida.contains(nummer), "webben visar inte {nummer}");
    }

    let client = connect_with(&server, &oauth_grant_for(&server, 1, "read").await.access).await;
    let organisations = client
        .call_tool(CallToolRequestParams::new("list_organisations"))
        .await
        .unwrap();
    let found = organisations.structured_content.unwrap()["organisations"][0]["id"].clone();
    assert_eq!(found, id.as_str());
    let result = call_tool(
        &client,
        "list_leverantorer",
        json!({ "organisation_id": found }),
    )
    .await;
    assert_eq!(
        text(&result).lines().skip(1).collect::<Vec<_>>(),
        [
            "2 Anna Snickare, Sverige, personnummer visas inte",
            "1 Kontorsgrossisten AB, Sverige, 556677-8899, SE556677889901, bankgiro 5555-5551 (förvalt)",
        ]
    );
    assert!(!whole(&result).contains("811218"), "{result:?}");
    let line = server.wait_for_log("tool=list_leverantorer");
    assert!(line.contains("user_id=1"), "{line}");
}
