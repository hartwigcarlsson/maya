//! Tester av den offentliga adressen, koden vid första start och `maya registration-code`.

mod common;

use std::{
    net::TcpListener,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use common::{Server, maya, sql};

/// Kör programmet tills det avslutas av sig självt och svarar med felkod, stdout och stderr.
fn run(command: &mut Command) -> (Option<i32>, String, String) {
    let start = Instant::now();
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            panic!("maya avslutades inte");
        }
        thread::sleep(Duration::from_millis(20));
    }
    let Output {
        status,
        stdout,
        stderr,
    } = child.wait_with_output().unwrap();
    (
        status.code(),
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Kontrollerar formen i K4 och K5 och svarar med koden.
fn assert_code_text(text: &str, base: &str) -> String {
    let link = text
        .lines()
        .find_map(|line| line.trim().strip_prefix(&format!("{base}/skapa-konto#")))
        .unwrap_or_else(|| panic!("länken saknas i:\n{text}"));
    let code = link.trim().to_owned();
    assert_eq!(code.len(), 14, "{code}");
    let expires = text
        .lines()
        .find_map(|line| line.strip_prefix(&format!("Engångskoden {code} gäller till ")))
        .unwrap_or_else(|| panic!("tiden saknas i:\n{text}"));
    // Svensk tid, till exempel 2026-12-20 15:32.
    let expires = expires.trim_end_matches('.');
    assert_eq!(expires.len(), 16, "{expires}");
    assert_eq!(&expires[4..5], "-");
    assert_eq!(&expires[10..11], " ");
    code
}

#[tokio::test]
async fn first_start_prints_registration_code() {
    let mut server = Server::launch(&["--log-level", "error"], &[], "En ny kod får du med");
    let log = server.log();

    assert!(
        log.contains("Maya har inget konto ännu. Skapa det första på"),
        "{log}"
    );
    let base = format!("http://localhost:{}", server.port());
    assert_code_text(&log, &base);
    assert!(
        log.contains("En ny kod får du med: maya registration-code"),
        "{log}"
    );
    assert!(
        !log.contains("nås på"),
        "loggnivån error släppte igenom info: {log}"
    );

    // Med en användare skrivs ingen kod.
    server.signal("TERM");
    server.wait_for_exit(Duration::from_secs(5));
    sql(
        server.data_dir.path(),
        "INSERT INTO user_account (user_handle, email, name, created_at)
         VALUES ('7d5a2c8e-0f6b-4b1e-9d3a-2f1c0e9b8a77', 'anna@example.se', 'Anna Andersson', '2026-12-20T12:00:00Z')",
    )
    .await;
    let restarted = Server::start_in(server.into_data_dir(), &[]);
    assert!(
        !restarted.log().contains("inget konto"),
        "{}",
        restarted.log()
    );
}

#[tokio::test]
async fn registration_code_command_works_while_the_server_runs() {
    let server = Server::start();
    let port = server.port().to_string();

    let (code, stdout, stderr) = run(maya(server.data_dir.path()).args([
        "registration-code",
        "--listen",
        &format!("127.0.0.1:{port}"),
    ]));

    assert_eq!(code, Some(0), "{stderr}");
    let text_code = assert_code_text(&stdout, &format!("http://localhost:{port}"));
    assert!(stdout.contains("nytt konto"), "{stdout}");
    assert!(
        !stderr.contains(&text_code),
        "koden står i loggen: {stderr}"
    );
}

#[tokio::test]
async fn registration_code_command_for_a_user() {
    let dir = tempfile::tempdir().unwrap();
    let (code, _, stderr) = run(maya(dir.path()).arg("registration-code"));
    assert_eq!(code, Some(0), "{stderr}");
    sql(
        dir.path(),
        "INSERT INTO user_account (user_handle, email, name, created_at)
         VALUES ('7d5a2c8e-0f6b-4b1e-9d3a-2f1c0e9b8a77', 'anna@example.se', 'Anna Andersson', '2026-12-20T12:00:00Z')",
    )
    .await;

    // Flaggorna går att skriva efter underkommandot, och adressens skiftläge spelar ingen roll.
    let (code, stdout, stderr) = run(maya(dir.path()).args([
        "registration-code",
        "--email",
        "Anna@Example.se",
        "--public-url",
        "https://maya.example.se",
    ]));
    assert_eq!(code, Some(0), "{stderr}");
    assert_code_text(&stdout, "https://maya.example.se");
    assert!(
        stdout.contains("Anna Andersson (anna@example.se)"),
        "{stdout}"
    );

    let (code, stdout, stderr) =
        run(maya(dir.path()).args(["registration-code", "--email", "bo@example.se"]));
    assert_eq!(code, Some(1), "{stdout}");
    assert!(
        stderr.contains("Det finns ingen användare med e-postadressen bo@example.se."),
        "{stderr}"
    );
    assert_eq!(stdout, "");
}

#[test]
fn startup_fails_with_ip_public_url() {
    let dir = tempfile::tempdir().unwrap();
    for url in [
        "http://192.168.1.10:3000",
        "https://[::1]",
        "http://maya.example.se",
    ] {
        let (code, _, stderr) = run(maya(dir.path()).args(["--public-url", url]));

        assert_eq!(code, Some(1), "{url}: {stderr}");
        assert!(
            stderr.contains("passkeys kräver ett värdnamn med HTTPS, eller localhost"),
            "{url}: {stderr}"
        );
        assert!(!stderr.contains("nås på"), "{stderr}");
    }
}

#[test]
fn public_url_flag_wins_over_environment() {
    let env = [("MAYA_PUBLIC_URL", "https://env.example.se")];
    let listen = format!("127.0.0.1:{}", free_port());
    let server = Server::launch(
        &[
            "--listen",
            &listen,
            "--public-url",
            "https://flag.example.se",
        ],
        &env,
        "nås på",
    );
    assert!(
        server.log().contains("nås på https://flag.example.se/"),
        "{}",
        server.log()
    );

    let listen = format!("127.0.0.1:{}", free_port());
    let server = Server::launch(&["--listen", &listen], &env, "nås på");
    assert!(
        server.log().contains("nås på https://env.example.se/"),
        "{}",
        server.log()
    );
}

#[test]
fn start_log_shows_public_url() {
    let listen = format!("127.0.0.1:{}", free_port());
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

    let line = server
        .log()
        .lines()
        .find(|line| line.contains("nås på"))
        .unwrap()
        .to_owned();
    assert!(line.contains("nås på https://maya.example.se/"), "{line}");
    assert!(!line.contains("127.0.0.1"), "{line}");
}

#[tokio::test]
async fn expired_sessions_are_purged_at_start() {
    let mut server = Server::start();
    server.signal("TERM");
    server.wait_for_exit(Duration::from_secs(5));
    for statement in [
        "INSERT INTO user_account (id, user_handle, email, name, created_at)
         VALUES (1, '7d5a2c8e-0f6b-4b1e-9d3a-2f1c0e9b8a77', 'anna@example.se', 'Anna Andersson', '2026-12-20T12:00:00Z')",
        "INSERT INTO passkey (id, user_id, credential_id, data, name, created_at)
         VALUES (1, 1, x'01', '{}', 'Firefox på Linux', '2026-12-20T12:00:00Z')",
        "INSERT INTO session (token_hash, user_id, passkey_id, created_at, expires_at)
         VALUES (x'01', 1, 1, '2026-12-20T12:00:00Z', '2026-12-20T12:00:01Z')",
        "INSERT INTO session (token_hash, user_id, passkey_id, created_at, expires_at)
         VALUES (x'02', 1, 1, '2026-12-20T12:00:00Z', '2999-01-01T00:00:00Z')",
    ] {
        sql(server.data_dir.path(), statement).await;
    }

    let server = Server::start_in(server.into_data_dir(), &[]);

    assert!(
        server.log().contains("raderade 1 utgångna sessioner"),
        "{}",
        server.log()
    );
    let hashes =
        common::query_blobs(server.data_dir.path(), "SELECT token_hash FROM session").await;
    assert_eq!(hashes, [vec![2]]);
}
