//! Tester av programmet utifrån: start, HTTP-svar, loggning och avslut.

mod common;

use std::{
    fs,
    io::Write,
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use common::{Server, client_with, create_session, maya, session, sql};
use reqwest::{StatusCode, header};
use serde_json::{Value, json};

#[test]
fn config_flag_wins_over_environment() {
    let dir = tempfile::tempdir().unwrap();
    let (from_env, from_flag) = (dir.path().join("env"), dir.path().join("flag"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_maya"));
    command
        .current_dir(dir.path())
        .env("MAYA_LISTEN", "127.0.0.1:0")
        .env("MAYA_DATA_DIR", &from_env)
        .env("MAYA_LOG_LEVEL", "error")
        .stderr(Stdio::piped());

    // Bara miljövariabler: databasen hamnar där de säger och inget loggas på nivån info.
    // Engångskoden skrivs ändå, eftersom den inte går genom loggen (krav K4).
    let log = log_of_short_run(&mut command);
    assert!(from_env.join("maya.db").is_file());
    assert!(!log.contains("INFO"), "{log}");
    assert!(log.starts_with("Maya har inget konto ännu."), "{log}");

    // Flaggorna vinner över samma miljövariabler.
    let port = free_port();
    let listen = format!("127.0.0.1:{port}");
    command
        .args(["--listen", &listen, "--log-level", "info", "--data-dir"])
        .arg(&from_flag);
    let log = log_of_short_run(&mut command);
    assert!(from_flag.join("maya.db").is_file());
    assert!(
        log.contains(&format!("nås på http://localhost:{port}/")),
        "{log}"
    );
}

#[tokio::test]
async fn healthz_reports_ok() {
    let server = Server::start();

    let response = reqwest::get(server.url("/healthz")).await.unwrap();

    assert_eq!(response.status(), 200);
    assert_eq!(
        response.json::<Value>().await.unwrap(),
        json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION"), "schema_version": 2 })
    );
}

#[tokio::test]
async fn healthz_reports_unreadable_database() {
    let server = Server::start();
    server.sql("DROP TABLE instance").await;

    let response = reqwest::get(server.url("/healthz")).await.unwrap();

    assert_eq!(response.status(), 503);
    let body = response.json::<Value>().await.unwrap();
    assert_eq!(body["status"], "error");
}

#[tokio::test]
async fn requests_are_logged() {
    let mut server = Server::start();

    reqwest::get(server.url("/healthz?secret=1")).await.unwrap();

    let line = server.wait_for_log("/healthz");
    for part in ["GET", "200", "ms"] {
        assert!(line.contains(part), "{part} saknas: {line}");
    }
    assert!(!line.contains("secret"), "query loggas: {line}");
}

#[tokio::test]
async fn front_page_is_rendered_on_the_server() {
    let server = Server::start();
    let token = session(&server).await;
    let response = client_with(Some(&token))
        .get(server.url("/"))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), 200);
    let html = response.text().await.unwrap();
    for part in [
        r#"<html lang="sv""#,
        ">maya<",
        "Systemstatus",
        "Version",
        ">0.1.0<",
        "Schemaversion",
        ">2<",
        "Databasen skapades",
        "Senast kontrollerad",
        "Igång",
        "Uppdatera",
        "/pkg/maya.wasm",
    ] {
        assert!(html.contains(part), "{part} saknas i:\n{html}");
    }
}

#[tokio::test]
async fn front_page_explains_an_unreadable_database() {
    let server = Server::start();
    let token = session(&server).await;
    server.sql("DROP TABLE instance").await;

    let html = client_with(Some(&token))
        .get(server.url("/"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    assert!(html.contains("Statusen gick inte att hämta"), "{html}");
    assert!(!html.contains("Igång"), "{html}");
    assert!(!html.contains("no such table"), "interna fel syns: {html}");
}

#[tokio::test]
async fn unknown_path_gives_404_in_the_same_layout() {
    let server = Server::start();
    let token = session(&server).await;

    let response = client_with(Some(&token))
        .get(server.url("/finns/inte"))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), 404);
    let html = response.text().await.unwrap();
    for part in [">maya<", "Sidan finns inte", r#"href="/""#] {
        assert!(html.contains(part), "{part} saknas i:\n{html}");
    }
}

#[tokio::test]
async fn without_session_pages_redirect_and_server_functions_refuse() {
    let server = Server::start();
    let expired = create_session(server.data_dir.path(), "2026-12-20T12:00:01Z").await;

    for token in [None, Some("finns-inte"), Some(expired.as_str())] {
        let client = client_with(token);
        let response = client.get(server.url("/")).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{token:?}");
        assert_eq!(response.headers()[header::LOCATION], "/logga-in?next=%2F");

        let response = client
            .get(server.url("/konto?flik=2"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.headers()[header::LOCATION],
            "/logga-in?next=%2Fkonto%3Fflik%3D2"
        );

        let response = client
            .post(server.url("/api/system_status"))
            .header(header::ORIGIN, server.url(""))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{token:?}");
        assert_eq!(response.text().await.unwrap(), "");
    }
}

#[tokio::test]
async fn foreign_origin_is_refused() {
    let server = Server::start();
    let token = session(&server).await;
    let client = client_with(Some(&token));

    for (origin, expected) in [
        (Some("https://example.com"), StatusCode::FORBIDDEN),
        (Some("http://127.0.0.1:1"), StatusCode::FORBIDDEN),
        (Some("null"), StatusCode::FORBIDDEN),
        (Some(server.url("").as_str()), StatusCode::OK),
        (None, StatusCode::OK),
    ] {
        let mut request = client.post(server.url("/api/system_status"));
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        let status = request.send().await.unwrap().status();
        assert_eq!(status, expected, "{origin:?}");
    }
    // Också inloggningens server functions, som inte kräver session.
    let status = client_with(None)
        .post(server.url("/api/auth/finns-inte"))
        .header(header::ORIGIN, "https://example.com")
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn wrong_host_is_redirected_to_the_public_url() {
    let server = Server::start();
    let port = server.port();
    let client = client_with(None);

    let response = client
        .get(format!("http://127.0.0.1:{port}/konto?x=1"))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(
        response.headers()[header::LOCATION],
        format!("http://localhost:{port}/konto?x=1")
    );
    for path in ["/healthz", "/mcp"] {
        let status = client
            .get(format!("http://127.0.0.1:{port}{path}"))
            .send()
            .await
            .unwrap()
            .status();
        assert_ne!(status, StatusCode::PERMANENT_REDIRECT, "{path}");
    }
}

#[tokio::test]
async fn protected_pages_are_not_cached() {
    let server = Server::start();
    let token = session(&server).await;

    let response = client_with(Some(&token))
        .get(server.url("/"))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
}

#[test]
fn shutdown_is_immediate_without_requests() {
    for signal in ["INT", "TERM"] {
        let mut server = Server::start();
        // En öppen anslutning utan anrop, som en webbläsare lämnar efter sig.
        let _idle = TcpStream::connect(&server.address).unwrap();
        server.signal(signal);
        let (status, elapsed) = server.wait_for_exit(Duration::from_secs(5));
        assert_eq!(status.code(), Some(0), "{signal}");
        assert!(elapsed < Duration::from_secs(2), "{signal}: {elapsed:?}");
    }
}

#[test]
fn shutdown_aborts_unfinished_request_after_ten_seconds() {
    let mut server = Server::start();
    let mut client = TcpStream::connect(&server.address).unwrap();
    // Anropet påbörjas men blir aldrig färdigt.
    client.write_all(b"GET /healthz HTTP/1.1\r\n").unwrap();
    thread::sleep(Duration::from_millis(200));

    server.signal("TERM");
    let (status, elapsed) = server.wait_for_exit(Duration::from_secs(15));

    assert_eq!(status.code(), Some(0));
    assert!(
        (9.5..12.0).contains(&elapsed.as_secs_f64()),
        "tog {elapsed:?}"
    );
}

#[test]
fn startup_fails_when_port_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_maya"));
    command
        .args(["--listen", &address, "--data-dir"])
        .arg(dir.path());

    assert_startup_fails(command, &[&address, "upptagen"]);
}

#[test]
fn startup_fails_when_data_dir_is_read_only() {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();

    assert_startup_fails(
        maya(dir.path()),
        &[dir.path().to_str().unwrap(), "går inte att skriva i"],
    );
}

#[tokio::test]
async fn startup_fails_when_migration_fails() {
    let mut server = Server::start();
    server.signal("TERM");
    server.wait_for_exit(Duration::from_secs(5));
    sql(
        server.data_dir.path(),
        "UPDATE _sqlx_migrations SET checksum = x'00'",
    )
    .await;

    assert_startup_fails(maya(server.data_dir.path()), &["migration 1", "maya.db"]);
}

/// Låter programmet starta, stoppar det och svarar med det som loggades.
fn log_of_short_run(command: &mut Command) -> String {
    let child = command.spawn().unwrap();
    thread::sleep(Duration::from_secs(1));
    Command::new("kill")
        .arg(child.id().to_string())
        .status()
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    text(&output)
}

fn assert_startup_fails(mut command: Command, message: &[&str]) {
    let start = Instant::now();
    let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(5) {
            child.kill().unwrap();
            panic!("maya startade fast det inte skulle gå");
        }
        thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    let text = text(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    for part in message {
        assert!(text.contains(part), "\"{part}\" saknas i: {text}");
    }
    assert!(!text.contains("nås på"), "{text}");
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}
