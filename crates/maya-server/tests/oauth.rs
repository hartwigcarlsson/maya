//! OAuth 2.1 för MCP över HTTP: metadata, registrering, godkännande, tokens och grinden (krav Q3).

mod common;

use common::{Server, client_with};
use reqwest::StatusCode;

/// En lång begäran till `/oauth/authorize` med värden som själva är kodade (risk R7).
fn long_authorize_query() -> String {
    let padding = "x".repeat(1500);
    format!(
        "/oauth/authorize?response_type=code&client_id=abc&state=a%2Bb%26c%23d%2525\
         &redirect_uri=http%3A%2F%2Flocalhost%3A5555%2Fcb%3Fx%3D1%26y%3D2&pad={padding}"
    )
}

#[tokio::test]
async fn gate_keeps_the_whole_query() {
    let server = Server::start();
    let target = long_authorize_query();
    assert!(target.len() > 1500);

    let response = client_with(None)
        .get(server.url(&target))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let location = response.headers()["location"].to_str().unwrap();
    let query = location.strip_prefix("/logga-in?").unwrap();
    let next: Vec<String> = url::form_urlencoded::parse(query.as_bytes())
        .filter(|(key, _)| key == "next")
        .map(|(_, value)| value.into_owned())
        .collect();
    assert_eq!(next, [target]);
}
