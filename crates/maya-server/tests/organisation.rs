//! Företagen över HTTP: sidorna, formulären utan JavaScript och kontrollen vid start
//! (krav Q4 och Q7).

// `generate_route_list(App)` bygger djupt nästlade typer, som i maya-app.
#![recursion_limit = "256"]

mod common;

use common::{Server, client_with, session};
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
