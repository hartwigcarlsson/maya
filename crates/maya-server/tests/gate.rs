//! Sessionsgrinden: de öppna vägarna, och att varje annan route är stängd (krav S10 och Q7).

// `generate_route_list(App)` bygger djupt nästlade typer, som i maya-app.
#![recursion_limit = "256"]

mod common;

use common::Server;
use leptos::server_fn::axum::server_fn_paths;
use leptos_axum::generate_route_list;
use maya_app::App;
use reqwest::{Client, StatusCode, redirect::Policy};

/// Vägarna som är öppna utan session, exakt som krav S10 och S18 räknar upp dem.
const OPEN: [&str; 2] = ["/logga-in", "/skapa-konto"];
const OAUTH: [&str; 6] = [
    "/.well-known/oauth-protected-resource",
    "/.well-known/oauth-protected-resource/mcp",
    "/.well-known/oauth-authorization-server",
    "/oauth/register",
    "/oauth/token",
    "/oauth/revoke",
];
const OPEN_PREFIXES: [&str; 3] = ["/api/auth/", "/pkg/", "/fonts/"];

fn is_open(path: &str) -> bool {
    OPEN.contains(&path)
        || OAUTH.contains(&path)
        || matches!(path, "/healthz" | "/mcp")
        || OPEN_PREFIXES.iter().any(|prefix| path.starts_with(prefix))
}

fn client() -> Client {
    Client::builder().redirect(Policy::none()).build().unwrap()
}

#[tokio::test]
async fn open_paths_need_no_session() {
    let server = Server::start();
    let client = client();

    for path in ["/skapa-konto", "/healthz"] {
        let response = client.get(server.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
    // Utan användare leder /logga-in till /skapa-konto (krav W17), inte till sig själv.
    let response = client.get(server.url("/logga-in")).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()["location"], "/skapa-konto");
    // Webbfilerna finns bara efter `cargo leptos build`. Grinden släpper igenom dem ändå.
    for path in [
        "/pkg/maya.css",
        "/fonts/inter-latin.woff2",
        "/api/auth/finns-inte",
    ] {
        let status = client.get(server.url(path)).send().await.unwrap().status();
        assert!(
            status == StatusCode::OK || status == StatusCode::NOT_FOUND,
            "{path}: {status}"
        );
    }
    let status = client
        .post(server.url("/api/auth/finns-inte"))
        .header("origin", server.url(""))
        .send()
        .await
        .unwrap()
        .status();
    assert!(
        status != StatusCode::SEE_OTHER && status != StatusCode::UNAUTHORIZED,
        "{status}"
    );
    // Utan token svarar kontrollen av token framför /mcp, inte grinden: den har en header.
    let response = client.get(server.url("/mcp")).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(response.headers().contains_key("www-authenticate"));
    for path in &OAUTH[..3] {
        let response = client.get(server.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
    for path in &OAUTH[3..] {
        let status = client.post(server.url(path)).send().await.unwrap().status();
        assert!(
            status != StatusCode::SEE_OTHER && status != StatusCode::UNAUTHORIZED,
            "{path}: {status}"
        );
    }
}

#[tokio::test]
async fn every_route_is_gated() {
    let server = Server::start();
    let client = client();
    let pages: Vec<String> = generate_route_list(App)
        .iter()
        .map(|route| route.path().to_owned())
        .collect();
    let functions: Vec<(&str, _)> = server_fn_paths().collect();
    assert!(pages.contains(&"/konto".to_owned()), "{pages:?}");
    assert!(
        functions
            .iter()
            .any(|(path, _)| *path == "/api/system_status"),
        "{functions:?}"
    );

    let mut checked = 0;
    for page in pages.iter().filter(|page| !is_open(page)) {
        let response = client.get(server.url(page)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{page}");
        checked += 1;
    }
    for (path, method) in functions.iter().filter(|(path, _)| !is_open(path)) {
        let response = client
            .request(method.clone(), server.url(path))
            .header("origin", server.url(""))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
        checked += 1;
    }
    assert!(checked >= 3, "bara {checked} vägar prövades");

    // En handskriven route som ingen har tänkt på är också stängd.
    for path in ["/finns/inte", "/api/finns-inte"] {
        let status = client.get(server.url(path)).send().await.unwrap().status();
        assert!(
            status == StatusCode::SEE_OTHER || status == StatusCode::UNAUTHORIZED,
            "{path}: {status}"
        );
    }
}
