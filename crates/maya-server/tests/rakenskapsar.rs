//! Räkenskapsår över det riktiga programmet (krav Q4 och Q5).

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    time::{Duration, Instant},
};

use common::{
    Browser, CallError, Server, client_with, file_names, maya, schema_version, session,
    session_for, step_4_data_dir,
};
use reqwest::{StatusCode, header};
use serde_json::{Value, json};

/// En fil från steg 4 får schemaversion 3 när servern startar, eftersom 0003 också körs, och en
/// kopia görs först (krav D20, D22 och D25 i spec 006, och acceptanstestets punkt 1).
#[tokio::test]
async fn step_4_file_is_migrated() {
    let step4 = step_4_data_dir().await;
    let path = step4.data_dir.path().join(format!("org/{}.db", step4.id));
    assert_eq!(schema_version(&path).await, 1);

    let server = Server::start_in(step4.data_dir, &[]);

    let data_dir = server.data_dir.path();
    assert_eq!(schema_version(&path).await, 3);
    let copies = file_names(&data_dir.join("kopior/org"));
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(
        copies[0].starts_with(&format!("{}.schema1.", step4.id)),
        "{copies:?}"
    );
    let copy = data_dir.join("kopior/org").join(&copies[0]);
    assert_eq!(schema_version(&copy).await, 1);
    let url = format!("sqlite://{}", path.display());
    let mut conn = <sqlx::SqliteConnection as sqlx::Connection>::connect(&url)
        .await
        .unwrap();
    let row: (String, String, String) =
        sqlx::query_as("SELECT id, organisationsnummer, name FROM organisation")
            .fetch_one(&mut conn)
            .await
            .unwrap();
    assert_eq!(
        row,
        (
            step4.id.clone(),
            "5566778899".to_owned(),
            "Exempelbolaget AB".to_owned()
        )
    );
}

/// Går kopian inte att skriva avslutas servern utan att migrera filen (krav D22 och
/// acceptanstestets punkt 13).
#[tokio::test]
async fn unwritable_copy_stops_the_server() {
    let step4 = step_4_data_dir().await;
    let data_dir = step4.data_dir.path();
    let path = data_dir.join(format!("org/{}.db", step4.id));
    let copies = data_dir.join("kopior");
    fs::create_dir(&copies).unwrap();
    fs::set_permissions(&copies, fs::Permissions::from_mode(0o555)).unwrap();

    let output = exit_output(maya(data_dir));

    fs::set_permissions(&copies, fs::Permissions::from_mode(0o755)).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(&format!("maya avbröts: företagets fil {}", path.display())),
        "{stderr}"
    );
    assert!(!stderr.contains("nås på http"), "{stderr}");
    assert_eq!(schema_version(&path).await, 1);
    assert!(file_names(&copies.join("org")).is_empty());
}

/// Kopiorna räknas inte som filer utan rad i registret (krav D23).
#[tokio::test]
async fn copies_are_not_orphans() {
    let step4 = step_4_data_dir().await;
    let server = Server::start_in(step4.data_dir, &[]);
    assert_eq!(
        file_names(&server.data_dir.path().join("kopior/org")).len(),
        1
    );
    let data_dir = server.into_data_dir();

    let server = Server::start_in(data_dir, &[]);

    let log = server.log();
    assert!(!log.contains("har ingen rad i registret"), "{log}");
    assert_eq!(
        file_names(&server.data_dir.path().join("kopior/org")).len(),
        1
    );
}

/// Hur lång tid starten tar med 200 filer från steg 4, med och utan nya migrationer (risk R4).
/// Mäter bara: `cargo test --release -- --ignored start_time_with_many_files --nocapture`.
#[tokio::test]
#[ignore = "mäter tiden, körs för hand"]
async fn start_time_with_many_files() {
    let step4 = step_4_data_dir().await;
    let data_dir = step4.data_dir.path();
    let template = data_dir.join(format!("org/{}.db", step4.id));
    // Filen fylls till 1 MB med en tabell som migrationerna inte rör.
    let url = format!("sqlite://{}", template.display());
    let mut conn = <sqlx::SqliteConnection as sqlx::Connection>::connect(&url)
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TABLE fyllnad (data BLOB) STRICT;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 256)
         INSERT INTO fyllnad SELECT randomblob(4000) FROM n;
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::Connection::close(conn).await.unwrap();
    println!(
        "en fil är {} kB",
        fs::metadata(&template).unwrap().len() / 1024
    );

    // 199 kopior av företaget med egna id och organisationsnummer i registret och i filen.
    let registry = format!("sqlite://{}", data_dir.join("maya.db").display());
    let mut maya_db = <sqlx::SqliteConnection as sqlx::Connection>::connect(&registry)
        .await
        .unwrap();
    for n in 1..200 {
        let id = format!("{:0>21}", n);
        let number = organisationsnummer(n);
        let path = data_dir.join(format!("org/{id}.db"));
        fs::copy(&template, &path).unwrap();
        let file = format!("sqlite://{}", path.display());
        let mut conn = <sqlx::SqliteConnection as sqlx::Connection>::connect(&file)
            .await
            .unwrap();
        // Identiteten är skyddad av en trigger, så raden byts med triggern borttagen.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "DROP TRIGGER organisation_identity_is_permanent;
             UPDATE organisation SET id = '{id}', organisationsnummer = '{number}';"
        )))
        .execute(&mut conn)
        .await
        .unwrap();
        sqlx::Connection::close(conn).await.unwrap();
        sqlx::query(
            "INSERT INTO organisation (id, organisationsnummer, name, registered_at, registered_by)
             VALUES (?, ?, 'Exempelbolaget AB', '2026-12-20T12:00:00Z', 1)",
        )
        .bind(&id)
        .bind(&number)
        .execute(&mut maya_db)
        .await
        .unwrap();
    }
    sqlx::Connection::close(maya_db).await.unwrap();

    let start = Instant::now();
    let server = Server::start_in(step4.data_dir, &[]);
    let with_migrations = start.elapsed();
    assert_eq!(
        file_names(&server.data_dir.path().join("kopior/org")).len(),
        200
    );
    let data_dir = server.into_data_dir();
    let start = Instant::now();
    let _server = Server::start_in(data_dir, &[]);
    let without = start.elapsed();
    println!("200 filer: {with_migrations:?} med nya migrationer, {without:?} utan");
    assert!(with_migrations < Duration::from_secs(60));
}

/// Ett giltigt organisationsnummer med löpnumret `n`, med kontrollsiffra enligt Luhn.
fn organisationsnummer(n: u32) -> String {
    let body = format!("556{n:06}");
    let sum: u32 = body
        .chars()
        .map(|c| c.to_digit(10).unwrap())
        .enumerate()
        .map(|(i, d)| {
            let d = if i % 2 == 0 { d * 2 } else { d };
            d / 10 + d % 10
        })
        .sum();
    format!("{body}{}", (10 - sum % 10) % 10)
}

/// Kör programmet tills det avslutas, högst 15 sekunder, och svarar med dess utdata. Ett
/// program som startar i stället stoppas, så att testet faller i stället för att hänga.
fn exit_output(mut command: std::process::Command) -> std::process::Output {
    let mut child = command.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().unwrap()
}

// Formuläret, server functions och loggen (krav Q5), med i dag 2026-12-22.

/// Dagen som testerna räknar med, som acceptanstestet (beslutet om dagens datum).
const TODAY: (&str, &str) = ("MAYA_TODAY", "2026-12-22");

/// En server med i dag 2026-12-22, användaren 1 med en session och Exempelbolaget AB.
struct Setup {
    server: Server,
    token: String,
    id: String,
}

impl Setup {
    async fn new() -> Self {
        let server = Server::launch(&[], &[TODAY], "nås på http");
        let token = session(&server).await;
        let id = register(&server, &token, "556677-8899", "Exempelbolaget AB").await;
        Self { server, token, id }
    }

    async fn post(
        &self,
        token: Option<&str>,
        path: &str,
        fields: &[(&str, &str)],
    ) -> reqwest::Response {
        post_form(&self.server, token, path, fields).await
    }

    fn form_path(&self) -> String {
        format!("/foretag/{}/rakenskapsar/nytt", self.id)
    }

    fn browser(&self, token: &str) -> Browser {
        let mut browser = Browser::new(&self.server);
        browser.cookie = Some(token.to_owned());
        browser
    }

    /// Lägger till det första året med JavaScript, som ett aktiebolag.
    async fn first_year(&self, start: &str, slut: &str, forsta: bool) {
        let result = self
            .browser(&self.token)
            .call(
                "/api/add_first_rakenskapsar",
                json!({ "id": self.id, "input": {
                    "foretagsform": "aktiebolag", "svar": "", "forsta": forsta,
                    "start": start, "slut": slut } }),
            )
            .await
            .unwrap();
        assert_eq!(result, json!({ "Added": { "id": self.id } }), "{result}");
    }

    /// Åren i filen, det senaste först, som `start slut stängd`.
    async fn years(&self) -> Vec<String> {
        org_rows(
            &self.server,
            &self.id,
            "SELECT start || ' ' || slut || ' ' || (stangt_at IS NOT NULL) FROM rakenskapsar ORDER BY start DESC",
        )
        .await
    }
}

async fn org_rows(server: &Server, id: &str, query: &str) -> Vec<String> {
    let path = server.data_dir.path().join(format!("org/{id}.db"));
    let url = format!("sqlite://{}", path.display());
    let mut conn = <sqlx::SqliteConnection as sqlx::Connection>::connect(&url)
        .await
        .unwrap();
    let rows = sqlx::query_scalar(sqlx::AssertSqlSafe(query.to_owned()))
        .fetch_all(&mut conn)
        .await
        .unwrap();
    sqlx::Connection::close(conn).await.unwrap();
    rows
}

/// Registrerar ett företag med formuläret och svarar med dess id.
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
        .trim_start_matches("/foretag/")
        .to_owned()
}

async fn post_form(
    server: &Server,
    token: Option<&str>,
    path: &str,
    fields: &[(&str, &str)],
) -> reqwest::Response {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish();
    client_with(token)
        .post(server.url(path))
        .header(header::ORIGIN, server.url(""))
        .header(header::ACCEPT, "text/html")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .unwrap()
}

async fn get(server: &Server, token: Option<&str>, path: &str) -> reqwest::Response {
    client_with(token)
        .get(server.url(path))
        .send()
        .await
        .unwrap()
}

/// Sidan utan den nonce som varje svar får slumpad, som i `organisation.rs`.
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

/// Taggen `<tag ...>` med `id`.
fn tag_with_id<'a>(html: &'a str, id: &str) -> &'a str {
    let marker = format!("id=\"{id}\"");
    let at = html
        .find(&marker)
        .unwrap_or_else(|| panic!("{id} finns inte:\n{html}"));
    let start = html[..at].rfind('<').unwrap();
    let end = at + html[at..].find('>').unwrap();
    &html[start..=end]
}

/// Texten i felet med `id`, eller `None`.
fn error_text(html: &str, id: &str) -> Option<String> {
    let marker = format!("id=\"{id}\"");
    let at = html.find(&marker)?;
    let rest = &html[at..];
    let text = &rest[rest.find('>')? + 1..rest.find("</p>")?];
    // Ikonen före texten.
    Some(
        text.rsplit_once("</svg>")
            .map_or(text, |(_, text)| text)
            .trim()
            .to_owned(),
    )
}

/// Krav S23, S24 och S27: vägarna kräver inloggning och koppling.
#[tokio::test]
async fn routes() {
    let setup = Setup::new().await;
    let server = &setup.server;
    let form = setup.form_path();
    let card = format!("/foretag/{}/rakenskapsar", setup.id);

    // Utan session.
    for path in [&form, &card] {
        let response = get(server, None, path).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert!(
            response.headers()[header::LOCATION]
                .to_str()
                .unwrap()
                .starts_with("/logga-in")
        );
    }
    let response = setup.post(None, &form, &[]).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(
        response.headers()[header::LOCATION]
            .to_str()
            .unwrap()
            .starts_with("/logga-in")
    );

    // Ägaren får formuläret, och /rakenskapsar leder till företagets sida.
    let response = get(server, Some(&setup.token), &form).await;
    assert_eq!(response.status(), StatusCode::OK);
    let html = response.text().await.unwrap();
    assert!(
        html.contains("<title>Lägg till räkenskapsår – Maya</title>"),
        "{html}"
    );
    let response = get(server, Some(&setup.token), &card).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        format!("/foretag/{}", setup.id)
    );

    // En annan användares företag och ett okänt id ger samma sida med 404.
    let other = session_for(server, 2).await;
    let unknown = "/foretag/V1StGXR8_Z5jdHi6B-myT";
    let mut pages = Vec::new();
    for path in [
        form.clone(),
        card.clone(),
        format!("{unknown}/rakenskapsar/nytt"),
        format!("{unknown}/rakenskapsar"),
        "/foretag/inte-ett-id/rakenskapsar/nytt".to_owned(),
    ] {
        let response = get(server, Some(&other), &path).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        let html = response.text().await.unwrap();
        assert!(html.contains("Sidan finns inte"), "{path}: {html}");
        pages.push(without_nonce(&html.replace(&path, "")));
    }
    // En annan användares företag ger samma sida som ett okänt id.
    assert_eq!(pages[0], pages[2]);
    assert_eq!(pages[1], pages[3]);
    let response = setup
        .post(
            Some(&other),
            &form,
            &[
                ("foretagsform", "aktiebolag"),
                ("start", "2026-01-01"),
                ("slut", "2026-12-31"),
            ],
        )
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(response.text().await.unwrap().contains("Sidan finns inte"));
    assert!(setup.years().await.is_empty());

    // Med ett år leder formuläret till företagets sida, och /rakenskapsar gör det alltid.
    setup.first_year("2026-01-01", "2026-12-31", false).await;
    for path in [&form, &card] {
        let response = get(server, Some(&setup.token), path).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert_eq!(
            response.headers()[header::LOCATION],
            format!("/foretag/{}", setup.id)
        );
    }
}

/// Ett fall i tabellen: form, svar, kryss, start, slut och de väntade felen med fältens id.
type Case<'a> = (
    &'a str,
    &'a str,
    bool,
    &'a str,
    &'a str,
    &'a [(&'a str, &'a str)],
);

/// Krav S25, W60 och W61: formuläret utan JavaScript.
#[tokio::test]
async fn form_without_javascript() {
    let setup = Setup::new().await;
    let form = setup.form_path();
    let latest = "Startdatum ska vara mellan 2000-01-01 och 2027-12-22.";
    // Inmatning: form, svar, kryss, start, slut. Väntat: fältets id, och texten.
    let cases: &[Case] = &[
        (
            "",
            "",
            false,
            "",
            "",
            &[
                ("foretagsform-error", "Välj företagsform."),
                ("start-error", "Skriv startdatum."),
                ("slut-error", "Skriv slutdatum."),
            ],
        ),
        (
            "handelsbolag",
            "",
            false,
            "2026-01-01",
            "2026-12-31",
            &[("svar-error", "Välj Ja eller Nej.")],
        ),
        (
            "aktiebolag",
            "",
            false,
            "2026/01/01",
            "2026-12-31",
            &[(
                "start-error",
                "Skriv datumet som ÅÅÅÅ-MM-DD, till exempel 2026-01-01.",
            )],
        ),
        (
            "aktiebolag",
            "",
            false,
            "2026-01-01",
            "31/12",
            &[(
                "slut-error",
                "Skriv datumet som ÅÅÅÅ-MM-DD, till exempel 2026-01-01.",
            )],
        ),
        (
            "aktiebolag",
            "",
            false,
            "2025-07-15",
            "2026-06-30",
            &[(
                "start-error",
                "Ett räkenskapsår börjar den första dagen i en månad. Kryssa i rutan om företaget startade den här dagen.",
            )],
        ),
        (
            "aktiebolag",
            "",
            false,
            "2026-07-01",
            "2027-06-29",
            &[(
                "slut-error",
                "Ett räkenskapsår slutar den sista dagen i en månad.",
            )],
        ),
        (
            "aktiebolag",
            "",
            false,
            "2026-07-01",
            "2027-05-31",
            &[(
                "slut-error",
                "Räkenskapsåret ska vara tolv månader. Kryssa i rutan om det är företagets första räkenskapsår.",
            )],
        ),
        (
            "aktiebolag",
            "",
            true,
            "2025-07-15",
            "2027-01-31",
            &[(
                "slut-error",
                "Företagets första räkenskapsår får vara högst arton månader.",
            )],
        ),
        (
            "handelsbolag",
            "ja",
            false,
            "2026-07-01",
            "2027-06-30",
            &[("slut-error", "Räkenskapsåret måste sluta den 31 december.")],
        ),
        (
            "aktiebolag",
            "",
            false,
            "2026-07-01",
            "2026-06-30",
            &[("slut-error", "Slutdatum ska vara efter startdatum.")],
        ),
        (
            "aktiebolag",
            "",
            false,
            "1999-12-01",
            "2000-11-30",
            &[("start-error", latest)],
        ),
    ];
    let ids = [
        "foretagsform-error",
        "svar-error",
        "start-error",
        "slut-error",
    ];
    for (form_value, svar, forsta, start, slut, expected) in cases {
        let mut fields = vec![
            ("foretagsform", *form_value),
            ("svar", *svar),
            ("start", *start),
            ("slut", *slut),
        ];
        if *forsta {
            fields.push(("forsta", "ja"));
        }
        let response = setup.post(Some(&setup.token), &form, &fields).await;
        assert_eq!(response.status(), StatusCode::OK, "{fields:?}");
        let html = response.text().await.unwrap();
        for id in ids {
            let want = expected
                .iter()
                .find(|(field, _)| *field == id)
                .map(|(_, text)| (*text).to_owned());
            assert_eq!(error_text(&html, id), want, "{id} för {fields:?}");
        }
        // Värdena står kvar.
        assert!(
            tag_with_id(&html, "start").contains(&format!("value=\"{start}\"")),
            "{html}"
        );
        assert!(
            tag_with_id(&html, "slut").contains(&format!("value=\"{slut}\"")),
            "{html}"
        );
        if !form_value.is_empty() {
            let option = format!("<option value=\"{form_value}\" selected");
            assert!(html.contains(&option), "{option}: {html}");
        }
        assert_eq!(
            tag_with_id(&html, "forsta").contains("checked"),
            *forsta,
            "{fields:?}"
        );
    }

    // Fokus på det första fältet med fel, och gruppen är kopplad till felet.
    let response = setup.post(Some(&setup.token), &form, &[]).await;
    let html = response.text().await.unwrap();
    assert!(
        tag_with_id(&html, "foretagsform").contains("autofocus"),
        "{html}"
    );
    assert!(!tag_with_id(&html, "start").contains("autofocus"), "{html}");
    let response = setup
        .post(
            Some(&setup.token),
            &form,
            &[
                ("foretagsform", "handelsbolag"),
                ("start", "2026-01-01"),
                ("slut", "2026-12-31"),
            ],
        )
        .await;
    let html = response.text().await.unwrap();
    assert!(
        tag_with_id(&html, "svar-ja").contains("autofocus"),
        "{html}"
    );
    let group = &html[html[..html.find("id=\"svar-ja\"").unwrap()]
        .rfind("<fieldset")
        .unwrap()..];
    assert!(
        group[..group.find('>').unwrap()].contains("svar-error"),
        "{group}"
    );
    assert!(setup.years().await.is_empty());

    // Ett giltigt år sparas och leder till företagets sida med beskedet.
    let response = setup
        .post(
            Some(&setup.token),
            &form,
            &[
                ("foretagsform", "aktiebolag"),
                ("svar", "ja"),
                ("forsta", "ja"),
                ("start", "2025-07-15"),
                ("slut", "2026-06-30"),
            ],
        )
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        format!("/foretag/{}", setup.id)
    );
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(
        cookie.starts_with(&format!("maya_rakenskapsar={};", setup.id)),
        "{cookie}"
    );
    assert_eq!(setup.years().await, ["2025-07-15 2026-06-30 0"]);
    // Svaret för en form utan frågan sparas inte (krav E5).
    assert_eq!(
        org_rows(
            &setup.server,
            &setup.id,
            "SELECT form || ' ' || coalesce(svar, 'NULL') FROM foretagsform"
        )
        .await,
        ["aktiebolag NULL"]
    );

    // Ett andra POST när året finns leder till företagets sida utan ändring.
    let response = setup
        .post(
            Some(&setup.token),
            &form,
            &[
                ("foretagsform", "stiftelse"),
                ("start", "2027-01-01"),
                ("slut", "2027-12-31"),
            ],
        )
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        format!("/foretag/{}", setup.id)
    );
    assert!(response.headers().get(header::SET_COOKIE).is_none());
    assert_eq!(setup.years().await.len(), 1);

    // Från en annan webbplats.
    let response = client_with(Some(&setup.token))
        .post(setup.server.url(&form))
        .header(header::ORIGIN, "https://example.com")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body("foretagsform=aktiebolag&start=2026-01-01&slut=2026-12-31")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

/// Utan JavaScript visas frågan alltid, med rubriken i W60.
#[tokio::test]
async fn question_is_shown_without_javascript() {
    let setup = Setup::new().await;
    let html = get(&setup.server, Some(&setup.token), &setup.form_path())
        .await
        .text()
        .await
        .unwrap();
    let fieldset = &html[html.find("<fieldset").unwrap()..];
    assert!(
        !fieldset[..fieldset.find('>').unwrap()].contains("hidden"),
        "{fieldset}"
    );
    assert!(html.contains("Bara för handelsbolag, kommanditbolag, samfällighetsföreningar och andra juridiska personer"));
    assert!(
        html.contains("Ska en fysisk person beskattas för hela eller en del av bolagets inkomst?")
    );
    assert!(!html.contains("type=\"date\""), "{html}");
    for id in ["start", "slut"] {
        let tag = tag_with_id(&html, id);
        for attribute in [
            "inputmode=\"numeric\"",
            "autocomplete=\"off\"",
            "spellcheck=\"false\"",
        ] {
            assert!(tag.contains(attribute), "{tag}");
        }
    }
}

/// Krav S26, Y7, Y10 och L1: server functions avgör själva.
#[tokio::test]
async fn server_functions() {
    let setup = Setup::new().await;
    setup.first_year("2025-07-15", "2026-06-30", true).await;
    let mut browser = setup.browser(&setup.token);
    let id = setup.id.clone();

    // Nästa år. Ett extra fält som slut används inte: servern räknar själv ut perioden.
    let result = browser
        .call(
            "/api/add_next_rakenskapsar",
            json!({ "id": id, "start": "2025-07-15", "slut": "2030-12-31" }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": { "period": "2026-07-01 – 2027-06-30" } })
    );
    // Samma anrop igen: året fanns redan.
    let result = browser
        .call(
            "/api/add_next_rakenskapsar",
            json!({ "id": id, "start": "2025-07-15" }),
        )
        .await
        .unwrap();
    assert_eq!(result, json!("AlreadyExists"));
    assert_eq!(
        setup.years().await,
        ["2026-07-01 2027-06-30 0", "2025-07-15 2026-06-30 0"]
    );
    let result = browser
        .call(
            "/api/add_next_rakenskapsar",
            json!({ "id": id, "start": "2026-07-01" }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": { "period": "2027-07-01 – 2028-06-30" } })
    );
    // Det senaste har inte börjat, och en äldre start säger att något har ändrats.
    for start in ["2027-07-01", "2025-07-15"] {
        let result = browser
            .call(
                "/api/add_next_rakenskapsar",
                json!({ "id": id, "start": start }),
            )
            .await
            .unwrap();
        assert_eq!(result, json!("Changed"), "{start}");
    }
    assert_eq!(setup.years().await.len(), 3);

    // Stängning av ett år som inte har tagit slut, och borttagning av ett stängt år, nekas.
    let result = browser
        .call(
            "/api/close_rakenskapsar",
            json!({ "id": id, "start": "2026-07-01" }),
        )
        .await
        .unwrap();
    assert_eq!(result, json!("Changed"));
    let result = browser
        .call(
            "/api/close_rakenskapsar",
            json!({ "id": id, "start": "2025-07-15" }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": { "period": "2025-07-15 – 2026-06-30" } })
    );
    let result = browser
        .call(
            "/api/remove_rakenskapsar",
            json!({ "id": id, "start": "2025-07-15" }),
        )
        .await
        .unwrap();
    assert_eq!(result, json!("Changed"));
    let result = browser
        .call(
            "/api/remove_rakenskapsar",
            json!({ "id": id, "start": "2026-07-01" }),
        )
        .await
        .unwrap();
    assert_eq!(result, json!("Changed"));
    let result = browser
        .call(
            "/api/remove_rakenskapsar",
            json!({ "id": id, "start": "2027-07-01" }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": { "period": "2027-07-01 – 2028-06-30" } })
    );
    assert_eq!(
        setup.years().await,
        ["2026-07-01 2027-06-30 0", "2025-07-15 2026-06-30 1"]
    );

    // En annan användare får samma svar som för ett okänt företag.
    let other = session_for(&setup.server, 2).await;
    let mut other = setup.browser(&other);
    let events = org_rows(
        &setup.server,
        &id,
        "SELECT CAST(count(*) AS TEXT) FROM handelse",
    )
    .await;
    for endpoint in [
        "add_next_rakenskapsar",
        "close_rakenskapsar",
        "remove_rakenskapsar",
    ] {
        let path = format!("/api/{endpoint}");
        let theirs = other
            .call(&path, json!({ "id": id, "start": "2026-07-01" }))
            .await;
        let unknown = other
            .call(
                &path,
                json!({ "id": "V1StGXR8_Z5jdHi6B-myT", "start": "2026-07-01" }),
            )
            .await;
        assert!(theirs.is_err(), "{endpoint}: {theirs:?}");
        assert_eq!(theirs, unknown, "{endpoint}");
    }
    let theirs = other.call("/api/rakenskapsar", json!({ "id": id })).await;
    assert_eq!(theirs, Ok(Value::Null));
    let theirs = other
        .call("/api/add_first_rakenskapsar", json!({ "id": id, "input": {
            "foretagsform": "aktiebolag", "svar": "", "forsta": false, "start": "2026-01-01", "slut": "2026-12-31" } }))
        .await;
    assert!(
        matches!(theirs, Err(CallError { status: 500, .. })),
        "{theirs:?}"
    );
    assert_eq!(
        org_rows(
            &setup.server,
            &id,
            "SELECT CAST(count(*) AS TEXT) FROM handelse"
        )
        .await,
        events
    );

    // Utan session 401, och från en annan webbplats 403, utan att något ändras.
    for endpoint in [
        "rakenskapsar",
        "new_rakenskapsar",
        "add_first_rakenskapsar",
        "add_next_rakenskapsar",
        "close_rakenskapsar",
        "remove_rakenskapsar",
    ] {
        let path = format!("/api/{endpoint}");
        let body = json!({ "id": id, "start": "2026-07-01" });
        let mut anonymous = Browser::new(&setup.server);
        let result = anonymous.call(&path, body.clone()).await;
        assert_eq!(result.unwrap_err().status, 401, "{endpoint}");
        let mut foreign = Browser::at(&setup.server.url(""), "https://example.com");
        foreign.cookie = Some(setup.token.clone());
        let result = foreign.call(&path, body).await;
        assert_eq!(result.unwrap_err().status, 403, "{endpoint}");
    }
    assert_eq!(
        org_rows(
            &setup.server,
            &id,
            "SELECT CAST(count(*) AS TEXT) FROM handelse"
        )
        .await,
        events
    );
}

/// Krav H3: varje ändring loggas med användarens id, företagets id och årets start och slut.
#[tokio::test]
async fn changes_are_logged() {
    let setup = Setup::new().await;
    setup.first_year("2025-07-15", "2026-06-30", true).await;
    let mut browser = setup.browser(&setup.token);
    let id = setup.id.clone();
    for (endpoint, start) in [
        ("add_next_rakenskapsar", "2025-07-15"),
        ("remove_rakenskapsar", "2026-07-01"),
        ("close_rakenskapsar", "2025-07-15"),
    ] {
        browser
            .call(
                &format!("/api/{endpoint}"),
                json!({ "id": id, "start": start }),
            )
            .await
            .unwrap();
    }
    std::thread::sleep(Duration::from_millis(200));

    let log = setup.server.log();
    for (text, start, slut) in [
        ("räkenskapsåret är tillagt", "2025-07-15", "2026-06-30"),
        ("nästa räkenskapsår är tillagt", "2026-07-01", "2027-06-30"),
        ("räkenskapsåret är borttaget", "2026-07-01", "2027-06-30"),
        ("räkenskapsåret är stängt", "2025-07-15", "2026-06-30"),
    ] {
        let line = log
            .lines()
            .find(|line| line.contains(text) && line.contains(&format!("start={start}")))
            .unwrap_or_else(|| panic!("{text} finns inte:\n{log}"));
        assert!(line.contains("user_id=1"), "{line}");
        assert!(line.contains(&format!("organisation_id={id}")), "{line}");
        assert!(line.contains(&format!("slut={slut}")), "{line}");
    }
    assert!(!log.contains("Exempelbolaget"), "{log}");
    assert!(!log.contains("556677"), "{log}");
    assert!(!log.contains("Anna Andersson"), "{log}");
}

/// `MAYA_TODAY` i debug-bygget (beslutet om dagens datum).
#[tokio::test]
async fn today_from_the_environment() {
    let mut server = Server::launch(&[], &[TODAY], "nås på http");
    let line = server.wait_for_log("MAYA_TODAY");
    assert!(
        line.contains("dagens datum är 2026-12-22 enligt MAYA_TODAY"),
        "{line}"
    );

    for value in ["2026-13-01", "20261222", "i dag"] {
        let data_dir = tempfile::tempdir().unwrap();
        let mut command = maya(data_dir.path());
        command.env("MAYA_TODAY", value);
        let output = exit_output(command);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{value}: {stderr}");
        assert!(stderr.contains("MAYA_TODAY"), "{stderr}");
    }
}
