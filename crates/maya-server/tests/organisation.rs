//! Företagen över HTTP: sidorna, formulären utan JavaScript och kontrollen vid start
//! (krav Q4 och Q7).

// `generate_route_list(App)` bygger djupt nästlade typer, som i maya-app.
#![recursion_limit = "256"]

mod common;

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

use common::{Server, client_with, create_session, maya, session};
use leptos_axum::generate_route_list;
use maya_app::App;
use reqwest::{StatusCode, header};

/// Ett formulär som webbläsaren skickar utan JavaScript, från serverns egen origin.
async fn post_form(
    server: &Server,
    token: Option<&str>,
    path: &str,
    fields: &[(&str, &str)],
) -> reqwest::Response {
    client_with(token)
        .post(server.url(path))
        .header(header::ORIGIN, server.url(""))
        .header(header::ACCEPT, "text/html")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form_body(fields))
        .send()
        .await
        .unwrap()
}

/// Fälten kodade som ett formulär, `application/x-www-form-urlencoded`.
fn form_body(fields: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish()
}

/// Taggen `<input ...>` för fältet `name`.
fn input_tag<'a>(html: &'a str, name: &str) -> &'a str {
    let marker = format!("name=\"{name}\"");
    let at = html
        .find(&marker)
        .unwrap_or_else(|| panic!("fältet {name} finns inte:\n{html}"));
    let start = html[..at].rfind("<input").unwrap();
    let end = at + html[at..].find('>').unwrap();
    &html[start..=end]
}

#[tokio::test]
async fn post_without_js_keeps_values() {
    let server = Server::start();
    let token = session(&server).await;

    let response = post_form(
        &server,
        Some(&token),
        "/foretag/nytt",
        &[("organisationsnummer", ""), ("namn", "Exempel AB")],
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get(header::LOCATION).is_none());
    let html = response.text().await.unwrap();
    assert!(html.contains("Skriv organisationsnumret."), "{html}");
    assert!(!html.contains("Skriv företagets namn."), "{html}");
    assert!(
        input_tag(&html, "namn").contains("value=\"Exempel AB\""),
        "{html}"
    );
    assert!(
        input_tag(&html, "organisationsnummer").contains("autofocus"),
        "{html}"
    );
    assert!(!input_tag(&html, "namn").contains("autofocus"), "{html}");
}

#[tokio::test]
async fn post_without_session() {
    let pages: Vec<String> = generate_route_list(App)
        .iter()
        .map(|route| route.path().to_owned())
        .collect();
    assert!(pages.contains(&"/foretag/nytt".to_owned()), "{pages:?}");

    let server = Server::start();
    let token = session(&server).await;
    let response = client_with(Some(&token))
        .get(server.url("/foretag/nytt"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = post_form(&server, Some(&token), "/foretag/nytt", &[]).await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = post_form(
        &server,
        None,
        "/foretag/nytt",
        &[
            ("organisationsnummer", "5566778899"),
            ("namn", "Exempel AB"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        "/logga-in?next=%2Fforetag%2Fnytt"
    );
}

#[tokio::test]
async fn foreign_origin_post() {
    let server = Server::start();
    let token = session(&server).await;

    for (origin, expected) in [
        ("https://example.com", StatusCode::FORBIDDEN),
        ("null", StatusCode::FORBIDDEN),
        (server.url("").as_str(), StatusCode::OK),
    ] {
        let status = client_with(Some(&token))
            .post(server.url("/foretag/nytt"))
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form_body(&[("organisationsnummer", ""), ("namn", "")]))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, expected, "{origin}");
    }
}

/// Två registrerade företag i en ny datakatalog, med användaren från `create_session`.
async fn registered_pair() -> (tempfile::TempDir, [String; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let db = maya_core::Database::open(dir.path()).await.unwrap();
    create_session(dir.path(), "2999-01-01T00:00:00Z").await;
    let organisations = maya_core::organisation::Organisations::new(&db);
    let mut ids = Vec::new();
    for (number, name) in [("556677-8899", "Exempel AB"), ("556000-0100", "Annat AB")] {
        let registered = organisations
            .register(maya_core::auth::UserId(1), number, name)
            .await
            .unwrap();
        ids.push(registered.id.to_string());
    }
    db.close().await;
    (dir, ids.try_into().unwrap())
}

fn org_file(dir: &Path, id: &str) -> PathBuf {
    dir.join("org").join(format!("{id}.db"))
}

/// Kör SQL direkt i ett företags fil.
async fn org_sql(dir: &Path, id: &str, statement: &'static str) {
    use sqlx::Connection;
    let url = format!("sqlite://{}", org_file(dir, id).display());
    let mut conn = sqlx::SqliteConnection::connect(&url).await.unwrap();
    sqlx::raw_sql(statement).execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
}

/// Startar servern och väntar på att den avslutas. Svarar med felkod och stderr.
fn failed_start(dir: &Path) -> (Option<i32>, String) {
    let mut child = maya(dir).stderr(Stdio::piped()).spawn().unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            panic!("maya startade fast det inte skulle gå");
        }
        thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// En fil i `org/` utan rad i registret varnas för och ligger kvar (krav D14).
#[tokio::test]
async fn orphan_file_is_logged() {
    let dir = tempfile::tempdir().unwrap();
    let orphan = org_file(dir.path(), "V1StGXR8_Z5jdHi6B-myT");
    std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
    std::fs::write(&orphan, "rest").unwrap();
    // Bara filer som slutar på .db räknas.
    std::fs::write(dir.path().join("org/anteckning.txt"), "x").unwrap();

    let mut server = Server::start_in(dir, &[]);

    let line = server.wait_for_log("V1StGXR8_Z5jdHi6B-myT.db");
    assert!(line.contains("WARN"), "{line}");
    assert!(!server.log().contains("anteckning"), "{}", server.log());
    assert_eq!(std::fs::read_to_string(&orphan).unwrap(), "rest");
}

/// Ett registrerat företag vars fil saknas stoppar starten, och filen skapas inte (krav D11
/// och D15).
#[tokio::test]
async fn missing_file_stops_start() {
    let (dir, [id, _]) = registered_pair().await;
    let path = org_file(dir.path(), &id);
    std::fs::remove_file(&path).unwrap();

    let (code, log) = failed_start(dir.path());

    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains(&format!("org/{id}.db")), "{log}");
    assert!(!path.exists());
}

/// En fil som inte hör till sitt företag stoppar starten (krav D15). Ett ändrat namn gör det
/// inte.
#[tokio::test]
async fn mismatched_file_stops_start() {
    // Två filer som har bytt namn med varandra.
    let (dir, [a, b]) = registered_pair().await;
    let (path_a, path_b) = (org_file(dir.path(), &a), org_file(dir.path(), &b));
    let swap = dir.path().join("org/swap");
    std::fs::rename(&path_a, &swap).unwrap();
    std::fs::rename(&path_b, &path_a).unwrap();
    std::fs::rename(&swap, &path_b).unwrap();
    let (code, log) = failed_start(dir.path());
    assert_eq!(code, Some(1), "{log}");
    // Båda filerna är fel. Kontrollen stannar vid den första.
    assert!(
        log.contains(&format!("org/{a}.db")) || log.contains(&format!("org/{b}.db")),
        "{log}"
    );

    // Rätt id men ett annat organisationsnummer, och en fil utan rad.
    for statement in [
        "DROP TRIGGER organisation_identity_is_permanent;
         UPDATE organisation SET organisationsnummer = '5560000100';",
        "DROP TRIGGER organisation_is_permanent; DELETE FROM organisation;",
    ] {
        let (dir, [a, _]) = registered_pair().await;
        org_sql(dir.path(), &a, statement).await;
        let (code, log) = failed_start(dir.path());
        assert_eq!(code, Some(1), "{statement}: {log}");
        assert!(log.contains(&format!("org/{a}.db")), "{statement}: {log}");
    }

    // Namnet jämförs inte.
    let (dir, [a, _]) = registered_pair().await;
    org_sql(
        dir.path(),
        &a,
        "UPDATE organisation SET name = 'Nytt namn AB'",
    )
    .await;
    let server = Server::start_in(dir, &[]);
    assert!(server.log().contains("nås på"), "{}", server.log());
}

/// En migration i företagets fil som har ändrats efter att den kördes stoppar starten (krav
/// D11).
#[tokio::test]
async fn changed_org_migration_stops_start() {
    let (dir, [a, _]) = registered_pair().await;
    org_sql(
        dir.path(),
        &a,
        "UPDATE _sqlx_migrations SET checksum = x'00' WHERE version = 1",
    )
    .await;

    let (code, log) = failed_start(dir.path());

    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains(&format!("org/{a}.db")), "{log}");
    assert!(log.contains("migration 1 "), "{log}");
}
