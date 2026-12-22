//! Registrering och inloggning över HTTP mot en authenticator i mjukvara (krav Q5).

mod common;

use std::{net::TcpListener, process::Stdio};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

use common::{Browser, Server, client_with, count, device, first_code, maya};
use reqwest::{Method, StatusCode, header};
use serde_json::json;

/// Ett konto för Anna med en passkey på `device`, och en inloggad webbläsare.
async fn anna(
    server: &Server,
    device: &mut maya_core::auth::soft_authenticator::SoftAuthenticator,
) -> Browser {
    let mut browser = Browser::new(server);
    browser
        .create_account(
            device,
            &first_code(server),
            "Anna Andersson",
            "anna@example.se",
        )
        .await
        .unwrap();
    browser
}

/// `maya registration-code` mot serverns datakatalog. Svarar med koden.
fn registration_code(server: &Server, email: Option<&str>) -> String {
    registration_code_with_log(server, email).0
}

/// Som `registration_code`, och kommandots logg.
fn registration_code_with_log(server: &Server, email: Option<&str>) -> (String, String) {
    let mut command = maya(server.data_dir.path());
    command.args(["registration-code", "--public-url", &server.url("")]);
    if let Some(email) = email {
        command.args(["--email", email]);
    }
    let output = command.stdout(Stdio::piped()).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let code = String::from_utf8(output.stdout)
        .unwrap()
        .split("/skapa-konto#")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    (code, String::from_utf8(output.stderr).unwrap())
}

#[tokio::test]
async fn full_flow_create_account_log_in_and_add_a_passkey() {
    let server = Server::start();
    let (mut first, mut second, mut third) = (device(&server), device(&server), device(&server));
    let code = first_code(&server);

    // Koden kontrolleras och gäller ett nytt konto.
    let mut browser = Browser::new(&server);
    let checked = browser
        .call(
            "/api/auth/check_code",
            json!({ "code": code.to_lowercase() }),
        )
        .await
        .unwrap();
    assert_eq!(checked["code"], code);
    assert_eq!(checked["user"], serde_json::Value::Null);

    // Kontot skapas, och webbläsaren är inloggad med den korta sessionen.
    let registered = browser
        .create_account(&mut first, &code, "Anna Andersson", "anna@example.se")
        .await
        .unwrap();
    assert_eq!(
        registered,
        json!({ "passkey_name": "Firefox på Linux", "new_account": true, "with_code": true })
    );
    assert!(browser.cookie.is_some());
    let account = browser.call("/api/account", json!({})).await.unwrap();
    assert_eq!(account["user"]["name"], "Anna Andersson");
    assert_eq!(account["user"]["initials"], "AA");
    assert_eq!(account["passkeys"].as_array().unwrap().len(), 1);

    // En annan webbläsare loggar in utan e-postadress.
    let mut other = Browser::new(&server);
    let next = other.login(&mut first, false).await.unwrap();
    assert_eq!(next, "/konto");
    let account = other.call("/api/account", json!({})).await.unwrap();
    assert_eq!(account["passkeys"][0]["current"], true);

    // En andra passkey läggs till från sessionen och loggar in.
    let started = other.call("/api/start_passkey", json!({})).await;
    let added = other.register(&mut second, started).await.unwrap();
    assert_eq!(
        added,
        json!({ "passkey_name": "Firefox på Linux 2", "new_account": false, "with_code": false })
    );
    let mut third_browser = Browser::new(&server);
    third_browser.login(&mut second, false).await.unwrap();
    let account = third_browser.call("/api/account", json!({})).await.unwrap();
    assert_eq!(account["passkeys"][1]["current"], true);

    // En kod för en befintlig användare lägger till en passkey men skapar inget konto.
    let code = registration_code(&server, Some("anna@example.se"));
    let mut recovering = Browser::new(&server);
    let checked = recovering
        .call("/api/auth/check_code", json!({ "code": code }))
        .await
        .unwrap();
    assert_eq!(checked["user"]["email"], "anna@example.se");
    let error = recovering
        .create_account(&mut third, &code, "Bo Berg", "bo@example.se")
        .await
        .unwrap_err();
    assert_eq!(error.problem, "code_invalid");
    let started = recovering
        .call("/api/auth/start_code_passkey", json!({ "code": code }))
        .await;
    let added = recovering.register(&mut third, started).await.unwrap();
    assert_eq!(added["new_account"], false);
    assert!(recovering.cookie.is_some());
    assert_eq!(count(server.data_dir.path(), "user_account").await, 1);
    assert_eq!(count(server.data_dir.path(), "passkey").await, 3);
}

#[tokio::test]
async fn counter_not_increased_is_stopped() {
    let mut server = Server::start();
    let mut first = device(&server);
    anna(&server, &mut first).await;
    let mut browser = Browser::new(&server);
    browser.login(&mut first, false).await.unwrap();
    browser.login(&mut first, false).await.unwrap();

    // En kopia av passkeyn med en räknare från förr.
    first.set_counter(0);
    let mut copy = Browser::new(&server);
    let error = copy.login(&mut first, false).await.unwrap_err();

    assert_eq!(error.problem, "possibly_copied");
    assert_eq!(copy.set_cookie, None);
    assert_eq!(copy.cookie, None);
    let line = server.wait_for_log("kan vara kopierad");
    assert!(
        line.contains("WARN") && line.contains("user_id=1"),
        "{line}"
    );
}

#[tokio::test]
async fn session_cookie_has_the_attributes() {
    let server = Server::start();
    let mut first = device(&server);
    let browser = anna(&server, &mut first).await;
    let short = browser.set_cookie.unwrap();
    assert!(short.starts_with("maya_session="), "{short}");
    for part in ["HttpOnly", "SameSite=Lax", "Path=/"] {
        assert!(short.contains(part), "{part}: {short}");
    }
    assert!(
        !short.contains("Max-Age") && !short.contains("Secure"),
        "{short}"
    );

    let mut long = Browser::new(&server);
    long.login(&mut first, true).await.unwrap();
    let long = long.set_cookie.unwrap();
    assert!(long.contains("Max-Age=2592000"), "{long}");
    assert!(!long.contains("Secure"), "{long}");
}

#[tokio::test]
async fn session_cookie_is_secure_behind_https() {
    let port = TcpListener::bind("127.0.0.1:0")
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
    // Som bakom en proxy med HTTPS: anropen går till porten med det offentliga värdnamnet.
    let base = format!("http://{listen}");
    let mut browser = Browser::at(&base, "https://maya.example.se");
    let mut first = maya_core::auth::soft_authenticator::SoftAuthenticator::new(
        "https://maya.example.se".parse().unwrap(),
    );
    let code = first_code(&server);
    let started = browser
        .request(Method::POST, "/api/auth/start_new_account")
        .header(header::HOST, "maya.example.se")
        .json(&json!({ "code": code, "name": "Anna Andersson", "email": "anna@example.se" }))
        .send()
        .await
        .unwrap();
    assert_eq!(started.status(), StatusCode::OK);
    let started: serde_json::Value = started.json().await.unwrap();
    let credential = first.register(started["challenge"].clone()).await;
    let response = browser
        .request(Method::POST, "/api/auth/finish_registration")
        .header(header::HOST, "maya.example.se")
        .json(&json!({ "ceremony": started["ceremony"], "credential": credential }))
        .send()
        .await
        .unwrap();
    browser.remember(&response);

    assert_eq!(response.status(), StatusCode::OK);
    let cookie = browser.set_cookie.unwrap();
    assert!(cookie.contains("; Secure"), "{cookie}");
}

#[tokio::test]
async fn login_replaces_token() {
    let server = Server::start();
    let mut first = device(&server);
    let mut browser = anna(&server, &mut first).await;
    let old = browser.cookie.clone().unwrap();
    assert_eq!(count(server.data_dir.path(), "session").await, 1);

    browser.login(&mut first, false).await.unwrap();

    assert_ne!(browser.cookie.as_deref(), Some(old.as_str()));
    assert_eq!(count(server.data_dir.path(), "session").await, 1);
    let response = client_with(Some(&old))
        .get(server.url("/"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn logout_is_a_post_that_deletes_the_session() {
    let mut server = Server::start();
    let mut first = device(&server);
    let mut browser = anna(&server, &mut first).await;

    // GET loggar inte ut.
    let response = browser
        .request(Method::GET, "/api/logout")
        .send()
        .await
        .unwrap();
    assert_ne!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(count(server.data_dir.path(), "session").await, 1);

    // Formuläret i toppmenyn, utan JavaScript.
    let response = browser
        .request(Method::POST, "/api/logout")
        .header(header::ACCEPT, "text/html")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .send()
        .await
        .unwrap();
    browser.remember(&response);

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/logga-in?utloggad");
    assert!(browser.set_cookie.as_deref().unwrap().contains("Max-Age=0"));
    assert_eq!(browser.cookie, None);
    assert_eq!(count(server.data_dir.path(), "session").await, 0);
    assert!(server.wait_for_log("utloggning").contains("user_id=1"));
}

#[tokio::test]
async fn field_errors_come_before_the_dialog() {
    let server = Server::start();
    let code = first_code(&server);
    let mut browser = Browser::new(&server);
    let mut start = async |code: &str, name: &str, email: &str| {
        browser
            .call(
                "/api/auth/start_new_account",
                json!({ "code": code, "name": name, "email": email }),
            )
            .await
            .map(|_| ())
            .map_err(|error| error.problem)
    };

    assert_eq!(
        start("", "Anna", "anna@example.se").await,
        Err("code_missing".into())
    );
    assert_eq!(
        start(&code, " ", "anna@example.se").await,
        Err("name_missing".into())
    );
    assert_eq!(
        start(&code, &"a".repeat(101), "anna@example.se").await,
        Err("name_too_long".into())
    );
    assert_eq!(
        start(&code, "Anna", "anna").await,
        Err("email_invalid".into())
    );
    assert_eq!(
        start("0000-0000-0000", "Anna", "anna@example.se").await,
        Err("code_invalid".into())
    );

    let mut first = device(&server);
    anna(&server, &mut first).await;
    let code = registration_code(&server, None);
    let mut browser = Browser::new(&server);
    let error = browser
        .call(
            "/api/auth/start_new_account",
            json!({ "code": code, "name": "Anna A", "email": "ANNA@example.se" }),
        )
        .await
        .unwrap_err();
    assert_eq!(error.problem, "email_taken");
    // Ingen registrering startade, så ingen passkey sparades på någon enhet.
    assert_eq!(count(server.data_dir.path(), "passkey").await, 1);

    for _ in 0..10 {
        let _ = browser
            .call("/api/auth/check_code", json!({ "code": "0000-0000-0000" }))
            .await;
    }
    let error = browser
        .call("/api/auth/check_code", json!({ "code": code }))
        .await
        .unwrap_err();
    assert_eq!(error.problem, "code_locked");
}

#[tokio::test]
async fn removed_passkey_ends_sessions() {
    let server = Server::start();
    let (mut first, mut second) = (device(&server), device(&server));
    let mut main = anna(&server, &mut first).await;
    let started = main.call("/api/start_passkey", json!({})).await;
    main.register(&mut second, started).await.unwrap();
    let mut private = Browser::new(&server);
    private.login(&mut second, false).await.unwrap();
    let second_id =
        private.call("/api/account", json!({})).await.unwrap()["passkeys"][1]["id"].clone();

    let removed = main
        .call("/api/remove_passkey", json!({ "id": second_id }))
        .await
        .unwrap();

    assert_eq!(removed["name"], "Firefox på Linux 2");
    assert_eq!(removed["disconnected"], 0);
    let error = private.call("/api/account", json!({})).await.unwrap_err();
    assert_eq!(error.status, 401);
    let account = main.call("/api/account", json!({})).await.unwrap();
    assert_eq!(account["passkeys"].as_array().unwrap().len(), 1);

    // Den sista passkeyn står kvar.
    let last = account["passkeys"][0]["id"].clone();
    let error = main
        .call("/api/remove_passkey", json!({ "id": last }))
        .await
        .unwrap_err();
    assert_eq!(error.problem, "last_passkey");
}

#[tokio::test]
async fn events_are_logged_without_secrets() {
    let mut server = Server::start();
    let (mut first, mut second) = (device(&server), device(&server));
    let code = first_code(&server);
    let started_log = server.log().lines().count();
    let mut main = anna(&server, &mut first).await;
    let started = main.call("/api/start_passkey", json!({})).await;
    main.register(&mut second, started).await.unwrap();
    let mut other = Browser::new(&server);
    other.login(&mut second, false).await.unwrap();
    let account = other.call("/api/account", json!({})).await.unwrap();
    other
        .call(
            "/api/remove_passkey",
            json!({ "id": account["passkeys"][0]["id"] }),
        )
        .await
        .unwrap();
    // Den borttagna passkeyn finns kvar på enheten.
    let error = Browser::new(&server)
        .login(&mut first, false)
        .await
        .unwrap_err();
    assert_eq!(error.problem, "unknown_passkey");
    let token = other.cookie.clone().unwrap();
    other
        .request(Method::POST, "/api/logout")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .send()
        .await
        .unwrap();
    let (new_code, code_log) = registration_code_with_log(&server, Some("anna@example.se"));
    assert!(
        code_log.contains("ny engångskod för en ny passkey user_id=1"),
        "{code_log}"
    );
    assert!(
        !code_log.contains(&new_code),
        "koden står i loggen:\n{code_log}"
    );

    for event in [
        "nytt konto",
        "ny passkey",
        "inloggning",
        "borttagen passkey",
        "utloggning",
    ] {
        // Fälten står efter meddelandet, så det här hittar bara händelsen själv.
        let line = server.wait_for_log(&format!("{event} user_id=1"));
        assert!(line.contains("INFO"), "{event}: {line}");
    }
    server.wait_for_log("misslyckad inloggning: okänd passkey user_id=1");
    let log: Vec<String> = server
        .log()
        .lines()
        .skip(started_log)
        .map(str::to_owned)
        .collect();
    let log = log.join("\n");
    let credential_ids =
        common::query_blobs(server.data_dir.path(), "SELECT credential_id FROM passkey").await;
    for secret in [code.as_str(), &code.replace('-', ""), token.as_str()] {
        assert!(!log.contains(secret), "{secret} står i loggen:\n{log}");
    }
    for id in credential_ids {
        let encoded = URL_SAFE_NO_PAD.encode(&id);
        assert!(
            !log.contains(&encoded),
            "credential-id står i loggen:\n{log}"
        );
    }
}

#[tokio::test]
async fn login_page_redirects() {
    let server = Server::start();
    let client = client_with(None);

    // Utan användare: till /skapa-konto.
    let response = client.get(server.url("/logga-in")).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/skapa-konto");

    let mut first = device(&server);
    let browser = anna(&server, &mut first).await;
    let response = client.get(server.url("/logga-in")).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // Inloggad: till next eller /.
    let client = client_with(browser.cookie.as_deref());
    for (path, target) in [
        ("/logga-in", "/"),
        ("/logga-in?next=%2Fkonto", "/konto"),
        ("/logga-in?next=%2F%2Fexample.com", "/"),
    ] {
        let response = client.get(server.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert_eq!(response.headers()[header::LOCATION], target, "{path}");
    }
}
