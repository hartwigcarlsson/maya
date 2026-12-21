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

use common::{Server, client_with, create_session, maya, session, session_for};
use leptos::server_fn::axum::server_fn_paths;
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

/// En GET med sessionen och eventuellt cookien för beskedet efter registreringen.
async fn get(server: &Server, token: &str, notice: Option<&str>, path: &str) -> reqwest::Response {
    let mut cookie = format!("maya_session={token}");
    if let Some(id) = notice {
        cookie.push_str(&format!("; maya_registrerat={id}"));
    }
    client_with(None)
        .get(server.url(path))
        .header(header::COOKIE, cookie)
        .send()
        .await
        .unwrap()
}

/// Registrerar ett företag med ett formulär utan JavaScript och svarar med dess id.
async fn register(server: &Server, token: &str, number: &str, name: &str) -> String {
    let response = post_form(
        server,
        Some(token),
        "/foretag/nytt",
        &[("organisationsnummer", number), ("namn", name)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .strip_prefix("/foretag/")
        .unwrap()
        .to_owned()
}

fn set_cookies(response: &reqwest::Response) -> Vec<String> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap().to_owned())
        .collect()
}

/// Sidan utan den nonce som varje svar får slumpad, så att två svar går att jämföra.
fn without_nonce(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = ["nonce=\"", "crossorigin=\""]
        .iter()
        .filter_map(|key| rest.find(key).map(|at| at + key.len()))
        .min()
    {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        rest = &rest[rest.find('"').unwrap()..];
    }
    out.push_str(rest);
    out
}

/// Dagen i dag i svensk tid, som `2026-12-21`.
fn today() -> String {
    let output = std::process::Command::new("date")
        .env("TZ", "Europe/Stockholm")
        .arg("+%F")
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

async fn count(server: &Server, table: &'static str) -> i64 {
    common::count(server.data_dir.path(), table).await
}

#[tokio::test]
async fn pages_without_session() {
    let pages: Vec<String> = generate_route_list(App)
        .iter()
        .map(|route| route.path().to_owned())
        .collect();
    for page in ["/foretag", "/foretag/nytt", "/foretag/{id}"] {
        assert!(pages.contains(&page.to_owned()), "{page}: {pages:?}");
    }
    let functions: Vec<&str> = server_fn_paths().map(|(path, _)| path).collect();
    for function in [
        "/api/organisations",
        "/api/organisation",
        "/api/register_organisation",
    ] {
        assert!(functions.contains(&function), "{function}: {functions:?}");
    }

    let server = Server::start();
    let client = client_with(None);
    for (path, next) in [
        ("/foretag", "%2Fforetag"),
        ("/foretag/nytt", "%2Fforetag%2Fnytt"),
        (
            "/foretag/V1StGXR8_Z5jdHi6B-myT",
            "%2Fforetag%2FV1StGXR8_Z5jdHi6B-myT",
        ),
    ] {
        let response = client.get(server.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert_eq!(
            response.headers()[header::LOCATION],
            format!("/logga-in?next={next}").as_str()
        );
    }
    let response = post_form(&server, None, "/foretag", &[]).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        "/logga-in?next=%2Fforetag"
    );
    for function in [
        "/api/organisations",
        "/api/organisation",
        "/api/register_organisation",
    ] {
        let status = client
            .post(server.url(function))
            .header(header::ORIGIN, server.url(""))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{function}");
    }
}

#[tokio::test]
async fn list_shows_own_organisations() {
    let server = Server::start();
    let token = session(&server).await;
    let other = session_for(&server, 2).await;

    let html = get(&server, &token, None, "/foretag")
        .await
        .text()
        .await
        .unwrap();
    assert!(html.contains("Ditt första företag"), "{html}");
    assert!(html.contains("action=\"/foretag\""), "{html}");

    register(&server, &token, "556677-8899", "Ödla AB").await;
    register(&server, &token, "556000-0100", "Alfa AB").await;
    register(&server, &other, "802479-1231", "Annans förening").await;

    let response = get(&server, &token, None, "/foretag").await;
    assert_eq!(response.status(), StatusCode::OK);
    let html = response.text().await.unwrap();
    assert!(!html.contains("Ditt första företag"), "{html}");
    assert!(!html.contains("Annans förening"), "{html}");
    let (alfa, odla) = (html.find("Alfa AB").unwrap(), html.find("Ödla AB").unwrap());
    assert!(alfa < odla, "{html}");
    assert!(
        html.contains("556677-8899") && html.contains("556000-0100"),
        "{html}"
    );
    assert!(html.contains(&today()), "{html}");
}

#[tokio::test]
async fn unknown_organisation_is_404() {
    let server = Server::start();
    let token = session(&server).await;
    let other = session_for(&server, 2).await;
    let foreign = register(&server, &other, "556677-8899", "Annans AB").await;

    let mut bodies = Vec::new();
    for path in [
        format!("/foretag/{foreign}"),
        "/foretag/V1StGXR8_Z5jdHi6B-myT".to_owned(),
        "/foretag/abc".to_owned(),
    ] {
        let response = get(&server, &token, None, &path).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        let html = response.text().await.unwrap();
        assert!(
            html.contains("<title>Sidan finns inte – Maya</title>"),
            "{path}: {html}"
        );
        assert!(!html.contains("Annans AB"), "{path}: {html}");
        bodies.push(without_nonce(&html));
    }
    assert_eq!(bodies[0], bodies[1]);
    assert_eq!(bodies[1], bodies[2]);
}

#[tokio::test]
async fn post_registers() {
    let server = Server::start();
    let token = session(&server).await;

    for (path, number, name) in [
        ("/foretag/nytt", "556677-8899", "Exempel AB"),
        ("/foretag", "16 5560000100", "Välkommen AB"),
    ] {
        let response = post_form(
            &server,
            Some(&token),
            path,
            &[("organisationsnummer", number), ("namn", name)],
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        let location = response.headers()[header::LOCATION]
            .to_str()
            .unwrap()
            .to_owned();
        let id = location.strip_prefix("/foretag/").unwrap().to_owned();
        assert_eq!(id.len(), 21, "{location}");
        assert_eq!(
            set_cookies(&response),
            [format!(
                "maya_registrerat={id}; HttpOnly; SameSite=Lax; Path=/; Max-Age=60"
            )]
        );

        // Beskedet visas en gång, och cookien tas bort i samma svar (krav W35).
        let response = get(&server, &token, Some(&id), &location).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            set_cookies(&response),
            ["maya_registrerat=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"]
        );
        let html = response.text().await.unwrap();
        assert!(
            html.contains(&format!("{name} är registrerat i Maya.")),
            "{html}"
        );
        let html = get(&server, &token, None, &location)
            .await
            .text()
            .await
            .unwrap();
        assert!(html.contains(name), "{html}");
        assert!(!html.contains("är registrerat i Maya."), "{html}");
    }
    assert_eq!(count(&server, "organisation").await, 2);
}

#[tokio::test]
async fn post_registers_with_secure_cookie() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let listen = format!("127.0.0.1:{port}");
    let server = Server::launch(
        &[
            "--listen",
            &listen,
            "--public-url",
            "https://maya.example.se",
        ],
        &[],
        "nås på",
    );
    let token = session(&server).await;

    // Som bakom en proxy med HTTPS: anropet går till porten med det offentliga värdnamnet.
    let response = client_with(Some(&token))
        .post(format!("http://{listen}/foretag/nytt"))
        .header(header::HOST, "maya.example.se")
        .header(header::ORIGIN, "https://maya.example.se")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form_body(&[
            ("organisationsnummer", "5566778899"),
            ("namn", "Exempel AB"),
        ]))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let cookies = set_cookies(&response);
    assert!(cookies[0].ends_with("; Max-Age=60; Secure"), "{cookies:?}");
}

#[tokio::test]
async fn post_errors() {
    let server = Server::start();
    let token = session(&server).await;
    let other = session_for(&server, 2).await;
    let taken = register(&server, &token, "556677-8899", "Exempel AB").await;
    let too_long = "x".repeat(201);

    let cases: Vec<(&str, &str, &str, Vec<&str>, &str)> = vec![
        (
            "",
            "",
            &token,
            vec!["Skriv organisationsnumret.", "Skriv företagets namn."],
            "organisationsnummer",
        ),
        (
            "55667a-8899",
            "Nytt AB",
            &token,
            vec!["Organisationsnumret ska ha tio siffror, till exempel 556677-8899."],
            "organisationsnummer",
        ),
        (
            "556677-889",
            "Nytt AB",
            &token,
            vec!["Organisationsnumret ska ha tio siffror, till exempel 556677-8899."],
            "organisationsnummer",
        ),
        (
            "556677-8898",
            "Nytt AB",
            &token,
            vec![
                "Organisationsnumret stämmer inte. Kontrollera siffrorna, någon är fel eller har bytt plats.",
            ],
            "organisationsnummer",
        ),
        (
            "811218-9876",
            "Nytt AB",
            &token,
            vec![
                "Numret ser ut som ett personnummer. Enskild firma går inte att registrera i Maya än.",
            ],
            "organisationsnummer",
        ),
        (
            "556000-0100",
            &too_long,
            &token,
            vec!["Namnet får ha högst 200 tecken."],
            "namn",
        ),
        (
            "556677-8899",
            "Nytt AB",
            &token,
            vec![
                "Organisationsnumret är redan registrerat i Maya.",
                "Öppna Exempel AB",
            ],
            "organisationsnummer",
        ),
        (
            "556677-8899",
            "Nytt AB",
            &other,
            vec![
                "Organisationsnumret är redan registrerat i Maya av en annan användare. Det går inte att få tillgång till ett företag som någon annan har registrerat än.",
            ],
            "organisationsnummer",
        ),
    ];
    for path in ["/foretag/nytt", "/foretag"] {
        for (number, name, user, messages, focused) in &cases {
            let response = post_form(
                &server,
                Some(user),
                path,
                &[("organisationsnummer", number), ("namn", name)],
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK, "{path} {number}");
            let html = response.text().await.unwrap();
            for message in messages {
                assert!(
                    html.contains(message),
                    "{path} {number}: {message} saknas i\n{html}"
                );
            }
            assert!(
                input_tag(&html, "organisationsnummer").contains(&format!("value=\"{number}\"")),
                "{path} {number}: {html}"
            );
            assert!(
                input_tag(&html, "namn").contains(&format!("value=\"{name}\"")),
                "{path} {number}: {html}"
            );
            assert!(
                input_tag(&html, focused).contains("autofocus"),
                "{path} {number}: {html}"
            );
            // Välkomstläget, även när användaren redan har ett företag (krav W28).
            assert_eq!(
                html.contains("Ditt första företag"),
                path == "/foretag",
                "{path}: {html}"
            );
            if messages[0].starts_with("Organisationsnumret är redan registrerat i Maya.") {
                let linked = *user == token.as_str();
                assert_eq!(
                    html.contains(&format!("href=\"/foretag/{taken}\"")),
                    linked,
                    "{html}"
                );
                assert_eq!(html.contains("Exempel AB"), linked, "{html}");
            }
        }
    }
    assert_eq!(count(&server, "organisation").await, 1);
}

#[tokio::test]
async fn notice_only_for_its_organisation() {
    let server = Server::start();
    let token = session(&server).await;
    let a = register(&server, &token, "556677-8899", "Första AB").await;
    let b = register(&server, &token, "556000-0100", "Andra AB").await;

    // Cookien för A visar inget besked på B:s sida och står kvar.
    let response = get(&server, &token, Some(&a), &format!("/foretag/{b}")).await;
    assert!(
        set_cookies(&response).is_empty(),
        "{:?}",
        set_cookies(&response)
    );
    let html = response.text().await.unwrap();
    assert!(!html.contains("är registrerat i Maya."), "{html}");

    // Server function som sidan anropar vid sidbyte i webbläsaren.
    let response = client_with(None)
        .post(server.url("/api/organisation"))
        .header(header::ORIGIN, server.url(""))
        .header(
            header::COOKIE,
            format!("maya_session={token}; maya_registrerat={a}"),
        )
        .json(&serde_json::json!({ "id": a }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        set_cookies(&response),
        ["maya_registrerat=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"]
    );
    let view: serde_json::Value = response.json().await.unwrap();
    assert_eq!(view["name"], "Första AB");
    assert_eq!(view["just_registered"], true);
}

#[tokio::test]
async fn register_server_function() {
    let server = Server::start();
    let token = session(&server).await;
    let call = |number: &'static str| {
        client_with(None)
            .post(server.url("/api/register_organisation"))
            .header(header::ORIGIN, server.url(""))
            .header(header::COOKIE, format!("maya_session={token}"))
            .json(&serde_json::json!({ "organisationsnummer": number, "namn": "Exempel AB" }))
            .send()
    };

    let response = call("556677-8899").await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let cookies = set_cookies(&response);
    let registered: serde_json::Value = response.json().await.unwrap();
    let id = registered["Registered"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        cookies,
        [format!(
            "maya_registrerat={id}; HttpOnly; SameSite=Lax; Path=/; Max-Age=60"
        )]
    );

    let refused: serde_json::Value = call("556677-8898").await.unwrap().json().await.unwrap();
    assert_eq!(refused["Invalid"]["number"], "CheckDigit", "{refused}");
    assert_eq!(count(&server, "organisation").await, 1);
}

#[tokio::test]
async fn registration_is_logged() {
    let mut server = Server::start();
    let token = session(&server).await;
    let id = register(&server, &token, "556677-8899", "Exempel AB").await;

    let line = server.wait_for_log("nytt företag");
    assert!(
        line.contains("user_id=1") && line.contains(&format!("organisation_id={id}")),
        "{line}"
    );

    let response = post_form(
        &server,
        Some(&token),
        "/foretag/nytt",
        &[("organisationsnummer", "556677-8899"), ("namn", "Igen AB")],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let line = server.wait_for_log("organisationsnumret är redan registrerat");
    assert!(line.contains("user_id=1"), "{line}");
    let log = server.log();
    for digits in ["556677", "778899", "5566778899"] {
        assert!(!log.contains(digits), "{digits} finns i loggen:\n{log}");
    }
}

/// Starttaggen som innehåller `marker`.
fn tag<'a>(html: &'a str, marker: &str) -> &'a str {
    let at = html
        .find(marker)
        .unwrap_or_else(|| panic!("{marker} finns inte:\n{html}"));
    // `..=at`, så att en markör som börjar med `<` ger sin egen tagg.
    let start = html[..=at].rfind('<').unwrap();
    let end = at + html[at..].find('>').unwrap();
    &html[start..=end]
}

/// Sidan som HTML, med sessionen.
async fn html(server: &Server, token: &str, path: &str) -> String {
    let response = get(server, token, None, path).await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response.text().await.unwrap()
}

/// Lucide-ikonen `name` finns i `html` med `aria-hidden` och storleken `size`. Ikonerna har
/// ingen klass med namnet, så de känns igen på sin första `path`.
fn assert_icon(html: &str, name: &str, size: u32) {
    let path = match name {
        "plus" => "d=\"M5 12h14\"",
        "arrow-left" => "d=\"m12 19-7-7 7-7\"",
        _ => panic!("okänd ikon {name}"),
    };
    let at = html
        .find(path)
        .unwrap_or_else(|| panic!("ikonen {name} finns inte:\n{html}"));
    let start = html[..at].rfind("<svg").unwrap();
    let svg = &html[start..start + html[start..].find('>').unwrap()];
    assert!(svg.contains("aria-hidden=\"true\""), "{svg}");
    assert!(svg.contains(&format!("width=\"{size}\"")), "{svg}");
}

#[tokio::test]
async fn top_menu_has_foretag() {
    let server = Server::start();
    let token = session(&server).await;
    let id = register(&server, &token, "556677-8899", "Exempel AB").await;

    for (path, current) in [
        ("/", false),
        ("/foretag", true),
        ("/foretag/nytt", true),
        (&format!("/foretag/{id}") as &str, true),
    ] {
        let body = html(&server, &token, path).await;
        let menu = &body[body.find("aria-label=\"Huvudmeny\"").unwrap()..];
        let menu = &menu[..menu.find("</nav>").unwrap()];
        let (status, foretag) = (menu.find(">Systemstatus</a>"), menu.find(">Företag</a>"));
        assert!(
            status.is_some() && foretag.is_some() && status < foretag,
            "{path}: {menu}"
        );
        let link = tag(menu, "href=\"/foretag\"");
        assert_eq!(
            link.contains("aria-current=\"page\""),
            current,
            "{path}: {link}"
        );
    }
}

#[tokio::test]
async fn list_page_html() {
    let server = Server::start();
    let token = session(&server).await;
    let id = register(&server, &token, "556677-8899", "Exempel AB").await;

    let body = html(&server, &token, "/foretag").await;
    assert!(body.contains("<title>Företag – Maya</title>"), "{body}");
    assert!(body.contains(">Företag</h1>"), "{body}");
    assert!(
        body.contains("Företag och föreningar du sköter ekonomin för i Maya."),
        "{body}"
    );
    let button = tag(&body, "m-button m-button--md m-button--primary");
    assert!(
        button.starts_with("<a") && button.contains("href=\"/foretag/nytt\""),
        "{button}"
    );
    assert_icon(&body, "plus", 18);
    let card = tag(&body, "m-card--flush");
    assert!(card.starts_with("<section"), "{card}");
    let table = tag(&body, "m-table--stack");
    let h1 = tag(&body, "<h1");
    let heading_id = h1.split("id=\"").nth(1).unwrap().split('"').next().unwrap();
    assert!(
        table.contains(&format!("aria-labelledby=\"{heading_id}\"")),
        "{table} {h1}"
    );
    let row = tag(&body, "<th scope=\"row\"");
    let cell = &body[body.find(row).unwrap() + row.len()..];
    assert!(
        cell.starts_with(&format!("<a href=\"/foretag/{id}\"")),
        "{row}{cell}"
    );
}

#[tokio::test]
async fn welcome_html() {
    let server = Server::start();
    let token = session(&server).await;

    let body = html(&server, &token, "/foretag").await;
    assert!(body.contains("<title>Företag – Maya</title>"), "{body}");
    for marker in ["m-ledger-lines", "m-card--form", "Ditt första företag"] {
        assert!(body.contains(marker), "{marker}: {body}");
    }
    assert!(
        body.contains(
            "Registrera det företag eller den förening du sköter ekonomin för. Fler lägger du till senare."
        ),
        "{body}"
    );
    let button = tag(
        &body,
        "m-button m-button--lg m-button--primary m-button--block",
    );
    assert!(
        button.starts_with("<button") && button.contains("type=\"submit\""),
        "{button}"
    );
    assert!(!body.contains(">Avbryt<"), "{body}");
    assert!(
        input_tag(&body, "organisationsnummer").contains("autofocus"),
        "{body}"
    );
    assert_form_texts(&body);
}

/// Hjälptexterna i W30 och texten i W39.
fn assert_form_texts(body: &str) {
    for text in [
        "<p class=\"m-field__hint\" id=\"organisationsnummer-hint\">Tio siffror, till exempel 556677-8899.</p>",
        "<p class=\"m-field__hint\" id=\"namn-hint\">Som det står i registreringsbeviset eller stadgarna.</p>",
        "<p class=\"m-field__hint\">Kontrollera uppgifterna. Ett registrerat företag går inte att ta bort, och organisationsnumret går inte att ändra. Namnet går inte att ändra än.</p>",
    ] {
        assert!(body.contains(text), "{text}: {body}");
    }
}

#[tokio::test]
async fn new_page_html() {
    let server = Server::start();
    let token = session(&server).await;

    let body = html(&server, &token, "/foretag/nytt").await;
    assert!(
        body.contains("<title>Registrera företag – Maya</title>"),
        "{body}"
    );
    assert!(body.contains(">Registrera företag</h1>"), "{body}");
    assert!(
        tag(&body, "class=\"app-org-form\"").contains("novalidate"),
        "{body}"
    );
    let number = input_tag(&body, "organisationsnummer");
    let name = input_tag(&body, "namn");
    for (input, attributes) in [
        (
            number,
            &[
                "inputmode=\"numeric\"",
                "autocomplete=\"off\"",
                "spellcheck=\"false\"",
                "aria-required=\"true\"",
                "aria-describedby=\"organisationsnummer-hint\"",
                "autofocus",
            ][..],
        ),
        (
            name,
            &[
                "autocomplete=\"organization\"",
                "spellcheck=\"false\"",
                "aria-required=\"true\"",
                "aria-describedby=\"namn-hint\"",
            ][..],
        ),
    ] {
        for attribute in attributes {
            assert!(input.contains(attribute), "{attribute}: {input}");
        }
        assert!(!input.contains(" required"), "{input}");
    }
    assert!(!name.contains("autofocus"), "{name}");
    assert_form_texts(&body);
    let primary = body
        .find("m-button m-button--md m-button--primary")
        .unwrap();
    let cancel = tag(&body, "m-button m-button--md m-button--ghost");
    assert!(cancel.contains("href=\"/foretag\""), "{cancel}");
    assert!(primary < body.find("m-button m-button--md m-button--ghost").unwrap());
    let card = &body[body.find("<h1").unwrap()..];
    assert_eq!(card.matches("m-button--primary").count(), 1, "{card}");

    let body = post_form(
        &server,
        Some(&token),
        "/foretag/nytt",
        &[("organisationsnummer", "556677-8898"), ("namn", "")],
    )
    .await
    .text()
    .await
    .unwrap();
    assert!(
        input_tag(&body, "organisationsnummer")
            .contains("aria-describedby=\"organisationsnummer-hint organisationsnummer-error\""),
        "{body}"
    );
    assert!(
        input_tag(&body, "namn").contains("aria-describedby=\"namn-hint namn-error\""),
        "{body}"
    );
    assert_form_texts(&body);
}

#[tokio::test]
async fn organisation_page_html() {
    let server = Server::start();
    let token = session(&server).await;
    let id = register(&server, &token, "5566778899", "Exempel AB").await;

    let body = html(&server, &token, &format!("/foretag/{id}")).await;
    assert!(body.contains("<title>Exempel AB – Maya</title>"), "{body}");
    let back = tag(&body, "app-back");
    assert!(body.contains(">Alla företag</a>"), "{body}");
    assert!(back.contains("href=\"/foretag\""), "{back}");
    assert_icon(&body, "arrow-left", 16);
    assert!(body.contains(">Exempel AB</h1>"), "{body}");
    assert!(body.contains(">Företagsuppgifter</h2>"), "{body}");
    assert!(
        body.contains("<dd class=\"m-num\">556677-8899</dd>"),
        "{body}"
    );
    let minute = format!("<dd class=\"m-num\">{} ", today());
    assert!(body.contains(&minute), "{minute}: {body}");
    assert!(body.contains("<dd>Anna Andersson</dd>"), "{body}");
    assert!(
        body.contains("Det finns inget mer att göra för företaget än. Räkenskapsår, kontoplan och bokföring kommer i senare versioner av Maya."),
        "{body}"
    );
}

/// Acceptanstest 13 i spec 003: en flyttad fil stoppar starten, och servern startar igen när
/// filen är tillbaka (krav D11 och D15).
#[tokio::test]
async fn a13_moved_file_stops_start() {
    let server = Server::start();
    let token = session(&server).await;
    let id = register(&server, &token, "16 5566778899", "Exempelbolaget AB").await;
    let dir = server.into_data_dir();
    let path = org_file(dir.path(), &id);
    let moved = dir.path().join("flyttad.db");
    std::fs::rename(&path, &moved).unwrap();

    let (code, log) = failed_start(dir.path());
    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains(&format!("org/{id}.db")), "{log}");
    assert!(!path.exists(), "filen skapades vid starten");

    std::fs::rename(&moved, &path).unwrap();
    let server = Server::start_in(dir, &[]);
    let body = html(&server, &token, "/foretag").await;
    assert!(
        body.contains(&format!("<a href=\"/foretag/{id}\">Exempelbolaget AB</a>")),
        "{body}"
    );
}
