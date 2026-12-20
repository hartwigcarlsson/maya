//! Tester av MCP-endpointen med en riktig MCP-klient.

mod common;

use std::time::Duration;

use common::Server;
use reqwest::{StatusCode, header};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, ClientConfig, ProtocolVersion},
    service::RunningService,
    transport::StreamableHttpClientTransport,
};
use serde_json::{Value, json};
use sqlx::{Connection, Row, SqliteConnection};

/// Ansluter med `initialize` och session, så som dagens klienter gör.
async fn connect(server: &Server) -> RunningService<RoleClient, ClientConfig> {
    ClientConfig::default()
        .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE)
        .serve(StreamableHttpClientTransport::from_uri(server.url("/mcp")))
        .await
        .unwrap()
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
    let transport = StreamableHttpClientTransport::from_uri(server.url("/mcp"));

    let client = ().serve(transport).await.unwrap();

    assert_eq!(client.list_all_tools().await.unwrap().len(), 1);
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
        "schema_version": 2,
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

/// Endpointen har ingen inloggning. Lägg inte till något tool här innan OAuth2 finns, se krav M4.
#[tokio::test]
async fn only_system_status_is_exposed() {
    let server = Server::start();
    let client = connect(&server).await;

    let names: Vec<_> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|tool| tool.name)
        .collect();

    assert_eq!(names, ["system_status"]);
}

#[tokio::test]
async fn origin_must_be_the_servers_own() {
    let server = Server::start();
    let port = server.address.rsplit(':').next().unwrap();
    let own = format!("http://{}", server.address);
    let localhost = format!("http://localhost:{port}");

    for (origin, expected) in [
        (None, StatusCode::OK),
        (Some(own.as_str()), StatusCode::OK),
        (Some(localhost.as_str()), StatusCode::OK),
        (Some("https://example.com"), StatusCode::FORBIDDEN),
        (Some("http://127.0.0.1:1"), StatusCode::FORBIDDEN),
        (Some("null"), StatusCode::FORBIDDEN),
    ] {
        let mut request = initialize(&server);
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
