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
        json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION"), "schema_version": 4 })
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
        ">4<",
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

/// Sidans HTML för `path`, med eller utan session.
async fn page(server: &Server, token: Option<&str>, path: &str) -> String {
    let response = client_with(token)
        .get(server.url(path))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response.text().await.unwrap()
}

/// Starttaggen som innehåller `needle`, från `<` till `>`.
fn tag<'a>(body: &'a str, needle: &str) -> &'a str {
    let at = body
        .find(needle)
        .unwrap_or_else(|| panic!("{needle} saknas i\n{body}"));
    let from = body[..at].rfind('<').unwrap();
    let to = at + body[at..].find('>').unwrap();
    &body[from..=to]
}

#[tokio::test]
async fn login_page_has_the_content_in_w8() {
    let server = Server::start();
    // Med en användare leder /logga-in inte vidare till /skapa-konto.
    common::session(&server).await;
    let body = page(&server, None, "/logga-in").await;

    for text in [
        "<title>Logga in – Maya</title>",
        ">Logga in</h1>",
        "m-rule-double",
        "Maya använder passkeys i stället för lösenord.",
        "Håll mig inloggad på den här enheten",
        "Annars loggas du ut när webbläsaren stängs, senast efter 12 timmar.",
        "Logga in med passkey",
        // En av sökvägarna i Lucides fingerprint-pattern.
        "M9 6.8a6 6 0 0 1 9 5.2v2",
        "href=\"/skapa-konto\"",
        "Har du fått en engångskod?",
        "Passkeys kräver JavaScript. Slå på JavaScript för den här sidan och ladda om.",
        "m-card--form",
    ] {
        assert!(body.contains(text), "{text} saknas i\n{body}");
    }
    assert!(tag(&body, "m-button--lg").contains("disabled"));
    for text in ["Använd en annan enhet", "Hjälp och support", "Logga ut"] {
        assert!(!body.contains(text), "{text} finns i\n{body}");
    }
}

#[tokio::test]
async fn create_account_page_has_the_fields_in_w10_and_w11() {
    let server = Server::start();
    let body = page(&server, None, "/skapa-konto").await;

    for text in [
        "<title>Skapa konto – Maya</title>",
        "Engångskod",
        "Tolv tecken. Koden står i terminalen där Maya startades, eller kommer från den som kör Maya.",
        ">Fortsätt<",
        "Har du redan en passkey?",
        "href=\"/logga-in\"",
        "Maya har inget konto ännu. Engångskoden för det första kontot står i terminalen där servern startades.",
    ] {
        assert!(body.contains(text), "{text} saknas i\n{body}");
    }
    let input = tag(&body, "id=\"code\"");
    for attribute in [
        "autocomplete=\"off\"",
        "autocapitalize=\"characters\"",
        "spellcheck=\"false\"",
    ] {
        assert!(input.contains(attribute), "{attribute} saknas i {input}");
    }

    // Med en användare står inte meningen om det första kontot.
    common::session(&server).await;
    let body = page(&server, None, "/skapa-konto").await;
    assert!(!body.contains("Maya har inget konto ännu"), "{body}");
}

#[tokio::test]
async fn top_menu_follows_w19() {
    let server = Server::start();
    let token = common::session(&server).await;

    let body = page(&server, Some(&token), "/").await;
    let link = tag(&body, "class=\"m-nav__link\"");
    assert!(
        link.contains("href=\"/\"") && link.contains("aria-current=\"page\""),
        "{link}"
    );
    assert!(body.contains(">Systemstatus</a>"), "{body}");
    let form = tag(&body, "app-nav__logout");
    assert!(
        form.contains("method=\"post\"") && form.contains("action=\"/api/logout\""),
        "{form}"
    );
    assert!(body.contains(">Logga ut</button>"), "{body}");
    let avatar = tag(&body, "class=\"m-avatar\"");
    assert!(avatar.contains("href=\"/konto\""), "{avatar}");
    assert!(
        avatar.contains("aria-label=\"Konto, Anna Andersson\""),
        "{avatar}"
    );
    assert!(body.contains(">AA</a>"), "{body}");

    let body = page(&server, None, "/logga-in").await;
    assert!(body.contains("m-wordmark"), "{body}");
    for text in ["Systemstatus", "Logga ut", "m-avatar"] {
        assert!(!body.contains(text), "{text} finns på /logga-in:\n{body}");
    }
}

#[tokio::test]
async fn account_page_lists_the_passkeys() {
    let server = Server::start();
    let token = common::session(&server).await;

    let body = page(&server, Some(&token), "/konto").await;
    for text in [
        "<title>Konto – Maya</title>",
        ">Konto</h1>",
        "Anna Andersson",
        "anna@example.se",
        "2026-12-20 13:00",
        "m-card m-card--flush",
        "m-table-scroll",
        "<th scope=\"row\"",
        "Firefox på Linux",
        "Används nu",
        "Inte använd än",
        "Lägg till passkey",
    ] {
        assert!(body.contains(text), "{text} saknas i\n{body}");
    }
    // Den enda passkeyn går inte att ta bort, och hjälptexten säger varför.
    let remove = tag(&body, "app-remove");
    assert!(remove.contains("disabled"), "{remove}");
    assert!(
        remove.contains("aria-label=\"Ta bort passkeyn Firefox på Linux\""),
        "{remove}"
    );
    assert!(
        remove.contains("aria-describedby=\"last-passkey\""),
        "{remove}"
    );
    let hint = tag(&body, "id=\"last-passkey\"");
    let after = &body[body.find(hint).unwrap() + hint.len()..];
    assert!(
        after.starts_with("Lägg till en passkey till innan du tar bort den här."),
        "{hint}{after}"
    );

    // Med två passkeys går båda att ta bort.
    server
        .sql(
            "INSERT INTO passkey (id, user_id, credential_id, data, name, created_at, last_used_at)
             VALUES (2, 1, x'02', '{}', 'Chrome på Android', '2026-12-20T12:00:00Z', '2026-12-20T12:30:00Z')",
        )
        .await;
    let body = page(&server, Some(&token), "/konto").await;
    assert!(
        body.contains("Chrome på Android") && body.contains("2026-12-20 13:30"),
        "{body}"
    );
    assert!(!body.contains("last-passkey"), "{body}");
    assert!(!tag(&body, "app-remove").contains("disabled"));
}

/// Krav S22: startloggen har MCP-adressen, `<issuer>/mcp`.
#[test]
fn startup_log_shows_mcp_address() {
    let server = Server::start();
    let port = server.port();
    let log = server.log();
    assert!(
        log.contains(&format!("nås på http://localhost:{port}/")),
        "{log}"
    );
    assert!(
        log.contains(&format!("http://localhost:{port}/mcp")),
        "{log}"
    );

    let server = Server::launch(
        &["--public-url", "https://maya.example.se/"],
        &[],
        "nås på https://maya.example.se/",
    );
    let log = server.log();
    assert!(log.contains("https://maya.example.se/mcp"), "{log}");
}
