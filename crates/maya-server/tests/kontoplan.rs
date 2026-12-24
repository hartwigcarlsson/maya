//! Kontoplanen över det riktiga programmet (krav Q5 i spec 006).

mod common;

use std::path::Path;

use common::{
    Browser, Server, client_with, file_names, schema_version, session, session_for, step_5_data_dir,
};
use reqwest::{StatusCode, header};
use serde_json::json;
use sqlx::{Connection, SqliteConnection};

/// Raderna i företagets tabeller från steg 5, som text.
async fn step_5_rows(path: &Path) -> Vec<String> {
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let rows = sqlx::query_scalar(
        "SELECT 'organisation ' || id || ' ' || organisationsnummer || ' ' || name FROM organisation
         UNION ALL
         SELECT 'foretagsform ' || form || ' ' || coalesce(svar, '-') || ' ' || kalenderar
         FROM foretagsform
         UNION ALL
         SELECT 'rakenskapsar ' || start || ' ' || slut || ' ' || forsta || ' '
                || coalesce(stangt_at, '-') FROM rakenskapsar
         UNION ALL
         SELECT 'handelse ' || id || ' ' || kind || ' ' || coalesce(form, '-') || ' '
                || coalesce(start, '-') || ' ' || coalesce(slut, '-') || ' ' || at || ' '
                || user_id || ' ' || user_name FROM handelse ORDER BY 1",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    rows
}

async fn count(path: &Path, table: &str) -> i64 {
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let count = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    count
}

/// En fil från steg 5 får schemaversion 3 när servern startar, med en kopia först, och raderna i
/// organisation, foretagsform, rakenskapsar och handelse är lika före och efter (krav D25, Q5 och
/// acceptanstestets punkt 1).
#[tokio::test]
async fn step_5_file_is_migrated() {
    let step5 = step_5_data_dir().await;
    let path = step5.data_dir.path().join(format!("org/{}.db", step5.id));
    assert_eq!(schema_version(&path).await, 2);
    let before = step_5_rows(&path).await;
    assert_eq!(before.len(), 5, "{before:?}");

    let server = Server::start_in(step5.data_dir, &[]);

    let data_dir = server.data_dir.path();
    assert_eq!(schema_version(&path).await, 3);
    let copies = file_names(&data_dir.join("kopior/org"));
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(
        copies[0].starts_with(&format!("{}.schema2.", step5.id)),
        "{copies:?}"
    );
    let copy = data_dir.join("kopior/org").join(&copies[0]);
    assert_eq!(schema_version(&copy).await, 2);
    assert_eq!(step_5_rows(&copy).await, before);
    assert_eq!(step_5_rows(&path).await, before);
    for table in [
        "kontoplan",
        "kontogrupp",
        "konto",
        "kontohandelse",
        "forslag",
        "forslag_andring",
    ] {
        assert_eq!(count(&path, table).await, 0, "{table}");
    }
    let log = server.log();
    assert!(log.contains("är kopierad till"), "{log}");
}

// Sidorna, formulären utan JavaScript, borttagningen och loggen (krav Q5).

/// En server med användaren 1 med en session och Exempelbolaget AB, utan kontoplan.
struct Setup {
    server: Server,
    token: String,
    id: String,
}

impl Setup {
    async fn new() -> Self {
        let server = Server::start();
        let token = session(&server).await;
        let id = register(&server, &token, "556677-8899", "Exempelbolaget AB").await;
        Self { server, token, id }
    }

    /// Med kontoplanen skapad genom formuläret.
    async fn created() -> Self {
        let setup = Self::new().await;
        let response = setup.post(Some(&setup.token), "/kontoplan/ny", &[]).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        setup
    }

    /// `/foretag/<id>` följt av `rest`.
    fn path(&self, rest: &str) -> String {
        format!("/foretag/{}{rest}", self.id)
    }

    /// POST till `/foretag/<id><rest>` som ett formulär från Maya.
    async fn post(
        &self,
        token: Option<&str>,
        rest: &str,
        fields: &[(&str, &str)],
    ) -> reqwest::Response {
        post_form(&self.server, token, &self.path(rest), fields, None).await
    }

    /// GET av `/foretag/<id><rest>` med sessionen och cookien för beskedet, om den finns.
    async fn get(&self, rest: &str, notice: Option<&str>) -> reqwest::Response {
        get_with(&self.server, Some(&self.token), &self.path(rest), notice).await
    }

    /// Sidan som HTML efter en omdirigering: följer `Location` med cookien för beskedet.
    async fn follow(&self, response: reqwest::Response) -> String {
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let location = location(&response);
        let notice = notice_cookie(&response);
        let response = get_with(
            &self.server,
            Some(&self.token),
            &location,
            notice.as_deref(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK, "{location}");
        response.text().await.unwrap()
    }

    async fn rows(&self, query: &str) -> Vec<String> {
        org_rows(&self.server, &self.id, query).await
    }

    async fn events(&self) -> usize {
        self.rows("SELECT typ FROM kontohandelse").await.len()
    }

    fn browser(&self, token: &str) -> Browser {
        let mut browser = Browser::new(&self.server);
        browser.cookie = Some(token.to_owned());
        browser
    }
}

async fn org_rows(server: &Server, id: &str, query: &str) -> Vec<String> {
    let path = server.data_dir.path().join(format!("org/{id}.db"));
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let rows = sqlx::query_scalar(sqlx::AssertSqlSafe(query.to_owned()))
        .fetch_all(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    rows
}

/// Registrerar ett företag med formuläret och svarar med dess id.
async fn register(server: &Server, token: &str, number: &str, name: &str) -> String {
    let response = post_form(
        server,
        Some(token),
        "/foretag/nytt",
        &[("organisationsnummer", number), ("namn", name)],
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    location(&response)
        .trim_start_matches("/foretag/")
        .to_owned()
}

async fn post_form(
    server: &Server,
    token: Option<&str>,
    path: &str,
    fields: &[(&str, &str)],
    origin: Option<&str>,
) -> reqwest::Response {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish();
    let origin = origin.map_or_else(|| server.url(""), str::to_owned);
    client_with(token)
        .post(server.url(path))
        .header(header::ORIGIN, origin)
        .header(header::ACCEPT, "text/html")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .unwrap()
}

/// GET med sessionen och, om den finns, cookien för beskedet.
async fn get_with(
    server: &Server,
    token: Option<&str>,
    path: &str,
    notice: Option<&str>,
) -> reqwest::Response {
    let mut cookies = Vec::new();
    if let Some(token) = token {
        cookies.push(format!("maya_session={token}"));
    }
    if let Some(notice) = notice {
        cookies.push(format!("maya_kontoplan={notice}"));
    }
    let mut request = client_with(None).get(server.url(path));
    if !cookies.is_empty() {
        request = request.header(header::COOKIE, cookies.join("; "));
    }
    request.send().await.unwrap()
}

fn location(response: &reqwest::Response) -> String {
    response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned()
}

/// Värdet i `Set-Cookie: maya_kontoplan=…`, om svaret har den.
fn notice_cookie(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| value.strip_prefix("maya_kontoplan="))
        .map(|value| value.split(';').next().unwrap().to_owned())
        .filter(|value| !value.is_empty())
}

/// Texten utan taggar och med `&quot;`, `&amp;` och `&nbsp;` som tecken, med blanksteg i följd
/// som ett.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace('\u{a0}', " ")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Texten i elementet med `id`, fram till det första `</tag>` efter det.
fn text_by_id(html: &str, id: &str, tag: &str) -> Option<String> {
    let at = html.find(&format!("id=\"{id}\""))?;
    let rest = &html[at..];
    let start = rest.find('>')? + 1;
    let end = rest.find(&format!("</{tag}>"))?;
    Some(plain(&rest[start..end]))
}

/// Beskedet i `.m-notice` överst på sidan.
fn notice(html: &str) -> Option<String> {
    let at = html.find("class=\"m-notice")?;
    let rest = &html[at..];
    Some(plain(&rest[rest.find('>')? + 1..rest.find("</div>")?]))
}

/// Taggen `<tag ...>` som innehåller `marker`.
fn tag<'a>(html: &'a str, marker: &str) -> &'a str {
    let at = html
        .find(marker)
        .unwrap_or_else(|| panic!("{marker} finns inte:\n{html}"));
    let start = html[..=at].rfind('<').unwrap();
    let end = at + html[at..].find('>').unwrap();
    &html[start..=end]
}

/// Sidan utan den nonce som varje svar får slumpad.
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

/// Kontona i tabellen, som numren i raderna `id="konto-<nummer>"`.
fn konto_rows(html: &str) -> Vec<String> {
    html.split("id=\"konto-")
        .skip(1)
        .map(|rest| rest[..rest.find('"').unwrap()].to_owned())
        .collect()
}

/// Fliken som är vald, som texten i länken.
fn selected_tab(html: &str) -> String {
    let html = html.replace("<span", " <span");
    let at = html
        .find("aria-current=\"true\"")
        .unwrap_or_else(|| panic!("ingen flik är vald:\n{html}"));
    let rest = &html[at..];
    plain(&rest[rest.find('>').unwrap() + 1..rest.find("</a>").unwrap()])
}

fn assert_login(response: &reqwest::Response, what: &str) {
    assert_eq!(response.status(), StatusCode::SEE_OTHER, "{what}");
    assert!(location(response).starts_with("/logga-in"), "{what}");
}

/// Krav S28 och S29: vägarna kräver inloggning och koppling.
#[tokio::test]
async fn routes() {
    let setup = Setup::new().await;
    let server = &setup.server;
    let pages = [
        "/kontoplan",
        "/kontoplan/ny",
        "/kontoplan/nytt-konto",
        "/kontoplan/konto/1930",
    ];
    let forms = [
        "/kontoplan/ny",
        "/kontoplan/nytt-konto",
        "/kontoplan/konto/1930",
    ];

    // Utan session.
    for rest in pages {
        let response = get_with(server, None, &setup.path(rest), None).await;
        assert_login(&response, rest);
    }
    for rest in forms {
        let response = setup.post(None, rest, &[("namn", "Bank")]).await;
        assert_login(&response, rest);
    }

    // Utan kontoplan leder tre av sidorna till "Skapa kontoplan".
    for rest in [
        "/kontoplan",
        "/kontoplan/nytt-konto",
        "/kontoplan/konto/1930",
    ] {
        let response = setup.get(rest, None).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{rest}");
        assert_eq!(location(&response), setup.path("/kontoplan/ny"), "{rest}");
    }
    let response = setup.get("/kontoplan/ny", None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let html = response.text().await.unwrap();
    assert!(
        html.contains("<title>Skapa kontoplan – Maya</title>"),
        "{html}"
    );

    // En annan användares företag, ett okänt id och ett som inte är ett id ger samma sida med 404.
    let other = session_for(server, 2).await;
    let unknown = "/foretag/V1StGXR8_Z5jdHi6B-myT";
    for rest in pages {
        let mut seen = Vec::new();
        for path in [
            setup.path(rest),
            format!("{unknown}{rest}"),
            format!("/foretag/inte-ett-id{rest}"),
        ] {
            let response = get_with(server, Some(&other), &path, None).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            let html = response.text().await.unwrap();
            assert!(html.contains("Sidan finns inte"), "{path}: {html}");
            assert!(!html.contains("Exempelbolaget"), "{path}: {html}");
            seen.push(without_nonce(&html.replace(&path, "")));
        }
        assert_eq!(seen[0], seen[1], "{rest}");
    }
    for rest in forms {
        let response = post_form(
            server,
            Some(&other),
            &setup.path(rest),
            &[("nummer", "6994"), ("namn", "Testkonto")],
            None,
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{rest}");
        assert!(response.text().await.unwrap().contains("Sidan finns inte"));
    }
    assert!(setup.rows("SELECT kalla FROM kontoplan").await.is_empty());

    // Med kontoplan leder "Skapa kontoplan" till kontoplanen, och ett konto som inte finns ger 404.
    let response = setup.post(Some(&setup.token), "/kontoplan/ny", &[]).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let response = setup.get("/kontoplan/ny", None).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), setup.path("/kontoplan"));
    for rest in [
        "/kontoplan",
        "/kontoplan/nytt-konto",
        "/kontoplan/konto/1930",
    ] {
        let response = setup.get(rest, None).await;
        assert_eq!(response.status(), StatusCode::OK, "{rest}");
    }
    for rest in [
        "/kontoplan/konto/1931",
        "/kontoplan/konto/abcd",
        "/kontoplan/konto/19300",
    ] {
        let response = setup.get(rest, None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{rest}");
        assert!(response.text().await.unwrap().contains("Sidan finns inte"));
    }
    // Formuläret för ett konto som inte finns leder till kontoplanen med beskedet (krav J9).
    let response = setup
        .post(
            Some(&setup.token),
            "/kontoplan/konto/1931",
            &[("namn", "Bank")],
        )
        .await;
    assert_eq!(location(&response), setup.path("/kontoplan?klass=1"));
    let html = setup.follow(response).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Konto 1931 finns inte längre.")
    );
}

/// Krav S30, U12 och W72: kontoplanen skapas utan JavaScript.
#[tokio::test]
async fn create_without_javascript() {
    let mut setup = Setup::new().await;

    // Från en annan webbplats nekas formuläret, och inget skapas.
    let response = post_form(
        &setup.server,
        Some(&setup.token),
        &setup.path("/kontoplan/ny"),
        &[],
        Some("https://example.com"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(setup.rows("SELECT kalla FROM kontoplan").await.is_empty());

    let response = setup.post(Some(&setup.token), "/kontoplan/ny", &[]).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), setup.path("/kontoplan"));
    let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(set_cookie.starts_with("maya_kontoplan="), "{set_cookie}");
    assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
    let html = setup.follow(response).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Kontoplanen är skapad med 130 konton.")
    );
    assert_eq!(
        text_by_id(&html, "konton-status", "p").as_deref(),
        Some("Visar 130 konton")
    );
    // Beskedet visas en gång.
    let html = setup.get("/kontoplan", None).await.text().await.unwrap();
    assert_eq!(notice(&html), None);

    let rows = setup.rows("SELECT CAST(count(*) AS TEXT) FROM konto").await;
    assert_eq!(rows, ["130"]);
    let events = setup.events().await;
    assert_eq!(events, 131);

    // Ett andra försök, till exempel från en flik som öppnades före det första.
    let response = setup.post(Some(&setup.token), "/kontoplan/ny", &[]).await;
    assert_eq!(location(&response), setup.path("/kontoplan"));
    let html = setup.follow(response).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Företaget har redan en kontoplan. Sidan är uppdaterad.")
    );
    assert_eq!(setup.events().await, events);
    assert_eq!(setup.rows("SELECT kalla FROM kontoplan").await.len(), 1);

    let line = setup.server.wait_for_log("kontoplanen är skapad");
    assert!(line.contains("user_id=1"), "{line}");
    assert!(
        line.contains(&format!("organisation_id={}", setup.id)),
        "{line}"
    );
}

/// Krav S31, W75, W76 och J9: formulären för konton utan JavaScript.
#[tokio::test]
async fn konto_forms() {
    let setup = Setup::created().await;
    let token = Some(setup.token.as_str());
    let long = "a".repeat(201);

    // Felen i "Lägg till konto", med värdena kvar.
    let cases: &[(&str, &str, Option<&str>, Option<&str>)] = &[
        (
            "",
            "",
            Some("Skriv kontonummer."),
            Some("Skriv kontots namn."),
        ),
        (
            "19a0",
            "Bank",
            Some("Kontonumret ska vara fyra siffror mellan 1000 och 8999."),
            None,
        ),
        (
            "999",
            "Bank",
            Some("Kontonumret ska vara fyra siffror mellan 1000 och 8999."),
            None,
        ),
        (
            "1930",
            "Bank",
            Some("Konto 1930 finns redan: Företagskonto."),
            None,
        ),
        (
            "6994",
            &long,
            None,
            Some("Namnet får vara högst 200 tecken."),
        ),
    ];
    for (nummer, namn, nummer_error, namn_error) in cases {
        let response = setup
            .post(
                token,
                "/kontoplan/nytt-konto",
                &[("nummer", nummer), ("namn", namn)],
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK, "{nummer}");
        let html = response.text().await.unwrap();
        assert!(
            html.contains("<title>Lägg till konto – Maya</title>"),
            "{html}"
        );
        assert_eq!(
            text_by_id(&html, "nummer-error", "p").as_deref(),
            *nummer_error,
            "{nummer}"
        );
        assert_eq!(
            text_by_id(&html, "namn-error", "p").as_deref(),
            *namn_error,
            "{nummer}"
        );
        assert!(
            tag(&html, "id=\"nummer\"").contains(&format!("value=\"{nummer}\"")),
            "{html}"
        );
        assert!(
            tag(&html, "id=\"namn\"").contains(&format!("value=\"{namn}\"")),
            "{html}"
        );
    }

    // Ett inaktivt konto med samma nummer har länken till kontot.
    let response = setup
        .post(
            token,
            "/kontoplan/konto/1940",
            &[("namn", "Övriga bankkonton")],
        )
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let response = setup
        .post(
            token,
            "/kontoplan/nytt-konto",
            &[("nummer", "1940"), ("namn", "Bank")],
        )
        .await;
    let html = response.text().await.unwrap();
    assert_eq!(
        text_by_id(&html, "nummer-error", "p").as_deref(),
        Some("Konto 1940 finns redan men är inaktivt: Övriga bankkonton. Öppna kontot")
    );
    assert!(
        html.contains(&format!("href=\"{}\"", setup.path("/kontoplan/konto/1940"))),
        "{html}"
    );

    // "Avbryt" ändrar inget.
    let events = setup.events().await;
    let response = setup
        .post(
            token,
            "/kontoplan/nytt-konto",
            &[("nummer", "6994"), ("namn", "Testkonto"), ("avbryt", "1")],
        )
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), setup.path("/kontoplan"));
    assert_eq!(setup.events().await, events);

    // Ett giltigt konto.
    let response = setup
        .post(
            token,
            "/kontoplan/nytt-konto",
            &[("nummer", " 6994 "), ("namn", " Testkonto ")],
        )
        .await;
    assert_eq!(
        location(&response),
        setup.path("/kontoplan?klass=6#konto-6994")
    );
    let html = setup.follow(response).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Konto 6994 Testkonto är tillagt i kontogrupp 69 Övriga externa kostnader.")
    );
    assert_eq!(selected_tab(&html), "5–6 Övriga externa kostnader 35");
    assert!(konto_rows(&html).contains(&"6994".to_owned()));

    // Nytt namn och inaktivt.
    let response = setup
        .post(
            token,
            "/kontoplan/konto/6994",
            &[("namn", "Avgifter för prov")],
        )
        .await;
    assert_eq!(
        location(&response),
        setup.path("/kontoplan?klass=6&inaktiva=1#konto-6994")
    );
    let html = setup.follow(response).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some(
            "Konto 6994 heter nu Avgifter för prov. Konto 6994 Avgifter för prov är inaktiverat. Det visas när du väljer Visa inaktiva."
        )
    );

    // Samma värden igen: ingen händelse.
    let events = setup.events().await;
    let response = setup
        .post(
            token,
            "/kontoplan/konto/6994",
            &[("namn", "Avgifter för prov")],
        )
        .await;
    let html = setup.follow(response).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Inget ändrades på konto 6994.")
    );
    assert_eq!(setup.events().await, events);

    // Aktivt igen.
    let response = setup
        .post(
            token,
            "/kontoplan/konto/6994",
            &[("namn", "Avgifter för prov"), ("aktiv", "1")],
        )
        .await;
    assert_eq!(
        location(&response),
        setup.path("/kontoplan?klass=6#konto-6994")
    );
    let html = setup.follow(response).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Konto 6994 Avgifter för prov är aktivt igen.")
    );

    // Fel på kontots sida, med värdena kvar.
    for (namn, error) in [
        ("  ", "Skriv kontots namn."),
        (long.as_str(), "Namnet får vara högst 200 tecken."),
    ] {
        let response = setup
            .post(token, "/kontoplan/konto/6994", &[("namn", namn)])
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let html = response.text().await.unwrap();
        assert!(
            html.contains("<title>Konto 6994 Avgifter för prov – Maya</title>"),
            "{html}"
        );
        assert_eq!(text_by_id(&html, "namn-error", "p").as_deref(), Some(error));
        assert!(
            tag(&html, "id=\"namn\"").contains(&format!("value=\"{namn}\"")),
            "{html}"
        );
        assert!(!tag(&html, "id=\"aktiv\"").contains("checked"), "{html}");
    }
    assert_eq!(
        setup
            .rows("SELECT namn || ' ' || aktiv FROM konto WHERE nummer = 6994")
            .await,
        ["Avgifter för prov 1"]
    );

    // "Avbryt" på kontots sida.
    let response = setup
        .post(
            token,
            "/kontoplan/konto/6994",
            &[("namn", "Annat"), ("avbryt", "1")],
        )
        .await;
    assert_eq!(
        location(&response),
        setup.path("/kontoplan?klass=6#konto-6994")
    );
    assert_eq!(
        setup
            .rows("SELECT namn FROM konto WHERE nummer = 6994")
            .await,
        ["Avgifter för prov"]
    );

    // Ett konto som har tagits bort under tiden.
    setup
        .browser(&setup.token)
        .call(
            "/api/remove_konto",
            json!({ "id": setup.id, "nummer": 6994 }),
        )
        .await
        .unwrap();
    let response = setup
        .post(
            token,
            "/kontoplan/konto/6994",
            &[("namn", "Avgifter för prov"), ("aktiv", "1")],
        )
        .await;
    assert_eq!(location(&response), setup.path("/kontoplan?klass=6"));
    let html = setup.follow(response).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Konto 6994 finns inte längre.")
    );

    // Från en annan webbplats.
    let events = setup.events().await;
    for rest in ["/kontoplan/nytt-konto", "/kontoplan/konto/1930"] {
        let response = post_form(
            &setup.server,
            token,
            &setup.path(rest),
            &[("nummer", "6995"), ("namn", "Molntjänster")],
            Some("https://example.com"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{rest}");
    }
    assert_eq!(setup.events().await, events);
}

/// Krav S32: borttagningen tar bara företagets id och kontots nummer och avgör själv.
#[tokio::test]
async fn remove_server_function() {
    let setup = Setup::created().await;
    let mut browser = setup.browser(&setup.token);

    let result = browser
        .call(
            "/api/remove_konto",
            json!({ "id": setup.id, "nummer": 1940 }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": { "location": setup.path("/kontoplan?klass=1") } })
    );
    assert!(notice_value(&browser).is_some());
    assert!(
        setup
            .rows("SELECT namn FROM konto WHERE nummer = 1940")
            .await
            .is_empty()
    );
    assert_eq!(
        setup
            .rows("SELECT typ || ' ' || namn_fore FROM kontohandelse WHERE nummer = 1940 AND typ = 'borttaget'")
            .await,
        ["borttaget Övriga bankkonton"]
    );
    // Igen: kontot finns inte längre. `Browser` tar cookien för beskedet för sessionen.
    browser.cookie = Some(setup.token.clone());
    let result = browser
        .call(
            "/api/remove_konto",
            json!({ "id": setup.id, "nummer": 1940 }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Changed": { "location": setup.path("/kontoplan?klass=1") } })
    );

    // En annan användares företag ger samma fel som ett okänt, och inget ändras.
    let events = setup.events().await;
    let other = session_for(&setup.server, 2).await;
    let mut other = setup.browser(&other);
    let theirs = other
        .call(
            "/api/remove_konto",
            json!({ "id": setup.id, "nummer": 1930 }),
        )
        .await;
    let unknown = other
        .call(
            "/api/remove_konto",
            json!({ "id": "V1StGXR8_Z5jdHi6B-myT", "nummer": 1930 }),
        )
        .await;
    assert!(theirs.is_err(), "{theirs:?}");
    assert_eq!(theirs, unknown);
    for endpoint in ["kontoplan_page", "konto_page", "new_kontoplan", "new_konto"] {
        let theirs = other
            .call(
                &format!("/api/{endpoint}"),
                json!({ "id": setup.id, "nummer": 1930, "query": "" }),
            )
            .await;
        let unknown = other
            .call(
                &format!("/api/{endpoint}"),
                json!({ "id": "V1StGXR8_Z5jdHi6B-myT", "nummer": 1930, "query": "" }),
            )
            .await;
        assert_eq!(theirs, Ok(json!("NotFound")), "{endpoint}");
        assert_eq!(theirs, unknown, "{endpoint}");
    }

    // Utan session 401, och från en annan webbplats 403.
    for endpoint in [
        "remove_konto",
        "kontoplan_page",
        "konto_page",
        "new_kontoplan",
        "new_konto",
    ] {
        let path = format!("/api/{endpoint}");
        let body = json!({ "id": setup.id, "nummer": 1930, "query": "" });
        let mut anonymous = Browser::new(&setup.server);
        let result = anonymous.call(&path, body.clone()).await;
        assert_eq!(result.unwrap_err().status, 401, "{endpoint}");
        let mut foreign = Browser::at(&setup.server.url(""), "https://example.com");
        foreign.cookie = Some(setup.token.clone());
        let result = foreign.call(&path, body).await;
        assert_eq!(result.unwrap_err().status, 403, "{endpoint}");
    }
    assert_eq!(setup.events().await, events);
    assert_eq!(
        setup
            .rows("SELECT namn FROM konto WHERE nummer = 1930")
            .await,
        ["Företagskonto"]
    );
}

/// Cookien för beskedet i det senaste svaret.
fn notice_value(browser: &Browser) -> Option<String> {
    browser
        .set_cookie
        .as_deref()
        .and_then(|value| value.strip_prefix("maya_kontoplan="))
        .map(|value| value.split(';').next().unwrap().to_owned())
        .filter(|value| !value.is_empty())
}

/// Krav S33, W73 och W85: filtret i queryn.
#[tokio::test]
async fn filter_in_query() {
    let setup = Setup::created().await;
    let page = async |query: &str| {
        setup
            .get(&format!("/kontoplan{query}"), None)
            .await
            .text()
            .await
            .unwrap()
    };

    let html = page("").await;
    assert!(
        html.contains("<title>Kontoplan – Exempelbolaget AB – Maya</title>"),
        "{html}"
    );
    assert_eq!(
        text_by_id(&html, "konton-status", "p").as_deref(),
        Some("Visar 130 konton")
    );
    assert_eq!(konto_rows(&html).len(), 130);
    assert_eq!(selected_tab(&html), "Alla 130");
    assert!(html.contains("<nav aria-label=\"Kontoklass\""), "{html}");
    assert!(html.contains("role=\"search\""), "{html}");
    assert!(
        html.contains("<th scope=\"rowgroup\" colspan=\"4\">19 Kassa och bank</th>"),
        "{html}"
    );

    let html = page("?klass=1&sok=1930").await;
    assert_eq!(konto_rows(&html), ["1930"]);
    assert_eq!(
        text_by_id(&html, "konton-status", "p").as_deref(),
        Some("Visar 1 av 130 konton Rensa sökningen")
    );
    assert!(
        html.contains("role=\"status\" id=\"konton-status\"")
            || tag(&html, "id=\"konton-status\"").contains("role=\"status\""),
        "{html}"
    );
    assert!(
        html.contains(&format!("href=\"{}\"", setup.path("/kontoplan?klass=1"))),
        "{html}"
    );
    assert_eq!(selected_tab(&html), "1 Tillgångar 1");
    // Antalen följer sökningen.
    assert!(
        plain(&html.replace("<span", " <span")).contains("2 Eget kapital och skulder 0"),
        "{html}"
    );

    for klass in ["5", "6", "5-6"] {
        let html = page(&format!("?klass={klass}")).await;
        assert_eq!(
            selected_tab(&html),
            "5–6 Övriga externa kostnader 34",
            "{klass}"
        );
    }
    let html = page("?klass=9").await;
    assert_eq!(selected_tab(&html), "Alla 130");
    assert_eq!(konto_rows(&html).len(), 130);

    let html = page("?klass=1&sok=%C3%B6vriga+externa").await;
    assert!(konto_rows(&html).is_empty());
    let text = plain(&html);
    assert!(
        text.contains("Inga konton i 1 Tillgångar matchar \"övriga externa\"."),
        "{text}"
    );
    assert!(
        text.contains("4 konton i andra kontoklasser matchar. Visa alla träffar"),
        "{text}"
    );
    assert!(
        html.contains(&format!(
            "href=\"{}\"",
            setup.path("/kontoplan?sok=%C3%B6vriga+externa")
        )),
        "{html}"
    );

    let html = page("?sok=zzz").await;
    let text = plain(&html);
    assert!(
        text.contains("Inga konton matchar sökningen. Visa alla konton"),
        "{text}"
    );

    // Inaktiva konton syns bara med inaktiva=1, och räknas i totalen.
    let response = setup
        .post(
            Some(&setup.token),
            "/kontoplan/konto/1940",
            &[("namn", "Övriga bankkonton")],
        )
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let html = page("?klass=1").await;
    assert!(!konto_rows(&html).contains(&"1940".to_owned()));
    assert_eq!(
        text_by_id(&html, "konton-status", "p").as_deref(),
        Some("Visar 14 av 130 konton")
    );
    let html = page("?klass=1&inaktiva=1").await;
    assert!(konto_rows(&html).contains(&"1940".to_owned()));
    assert!(
        tag(&html, "name=\"inaktiva\"").contains("checked"),
        "{html}"
    );
}

/// Krav H6: varje ändring i webben loggas med användaren, företaget, typen och numret.
#[tokio::test]
async fn changes_are_logged() {
    let mut setup = Setup::created().await;
    let token = Some(setup.token.as_str());
    setup
        .post(
            token,
            "/kontoplan/nytt-konto",
            &[("nummer", "6994"), ("namn", "Testkonto")],
        )
        .await;
    setup
        .post(
            token,
            "/kontoplan/konto/6994",
            &[("namn", "Avgifter för prov")],
        )
        .await;
    setup
        .post(
            token,
            "/kontoplan/konto/6994",
            &[("namn", "Avgifter för prov"), ("aktiv", "1")],
        )
        .await;
    setup
        .browser(&setup.token)
        .call(
            "/api/remove_konto",
            json!({ "id": setup.id, "nummer": 6994 }),
        )
        .await
        .unwrap();
    // Borttagningen är den sista ändringen, och loggen har då alla raderna.
    setup.server.wait_for_log("borttaget");
    let log = setup.server.log();
    for typ in [
        "tillagt",
        "namn_andrat",
        "inaktiverat",
        "aktiverat",
        "borttaget",
    ] {
        let line = log
            .lines()
            .find(|line| {
                line.contains("kontot är ändrat") && line.contains(&format!("typ=\"{typ}\""))
                    || line.contains("kontot är ändrat") && line.contains(&format!("typ={typ}"))
            })
            .unwrap_or_else(|| panic!("{typ} finns inte:\n{log}"));
        assert!(line.contains("user_id=1"), "{line}");
        assert!(
            line.contains(&format!("organisation_id={}", setup.id)),
            "{line}"
        );
        assert!(line.contains("nummer=6994"), "{line}");
    }
    assert!(!log.contains("Testkonto"), "{log}");
    assert!(!log.contains("Avgifter"), "{log}");
    assert!(!log.contains("Anna Andersson"), "{log}");
}

// Förslagen i webben (krav S32, G6–G10, W77–W80 och Q5).

/// Förslagen i företagets fil, med `maya-core` på serverns datakatalog medan servern körs.
async fn forslag_core(server: &Server) -> maya_core::forslag::Forslag {
    let db = maya_core::Database::open(server.data_dir.path())
        .await
        .unwrap();
    maya_core::forslag::Forslag::new(&db, maya_core::auth::Clock::default())
}

/// Sparar ett förslag genom tillgången för `user`, från programmet `program`, och svarar med
/// dess id.
async fn propose(
    setup: &Setup,
    user: i64,
    program: Option<&str>,
    andringar: &[(maya_core::forslag::AndringTyp, i64, Option<&str>)],
) -> i64 {
    use maya_core::forslag::{Avsandare, NyAndring, NyttForslag};

    forslag_core(&setup.server)
        .await
        .create(
            maya_core::auth::UserId(user),
            &maya_core::organisation::OrganisationId::parse(&setup.id).unwrap(),
            &NyttForslag {
                motivering: "Kontot behövs för molntjänster.".to_owned(),
                andringar: andringar
                    .iter()
                    .map(|(typ, nummer, namn)| NyAndring {
                        typ: *typ,
                        nummer: *nummer,
                        namn: namn.map(str::to_owned),
                    })
                    .collect(),
            },
            &Avsandare {
                grant_id: user,
                client_id: "klienten-i-testet".to_owned(),
                client_name: program.map(str::to_owned),
            },
        )
        .await
        .unwrap()
        .id
}

/// Kontoplanens sida som JSON från server function, med förslagen.
async fn page_json(setup: &Setup, browser: &mut Browser) -> serde_json::Value {
    let page = browser
        .call(
            "/api/kontoplan_page",
            json!({ "id": setup.id, "query": "" }),
        )
        .await
        .unwrap();
    page["View"].clone()
}

/// Krav S32, G6–G9 och H6: godkänn, avvisa och ångra tar bara företagets id och förslagets id,
/// prövar reglerna på nytt och loggas.
#[tokio::test]
async fn forslag_server_functions() {
    use maya_core::forslag::AndringTyp::{BytNamn, LaggTill};

    let mut setup = Setup::created().await;
    let mut browser = setup.browser(&setup.token);
    let program = Some("Claude Code (maya)");

    // Godkänn, med extra fält för ändringar som servern inte använder.
    let first = propose(
        &setup,
        1,
        program,
        &[(LaggTill, 6995, Some("Molntjänster"))],
    )
    .await;
    let page = page_json(&setup, &mut browser).await;
    assert_eq!(page["forslag"][0]["id"], json!(first));
    assert_eq!(page["forslag"][0]["program"], json!("Claude Code (maya)"));
    assert_eq!(page["forslag"][0]["genom"], json!("genom din tillgång"));
    assert_eq!(
        page["forslag"][0]["andringar"][0],
        json!({
            "typ": "Lägg till",
            "nummer": 6995,
            "namn": "Molntjänster",
            "note": "Kontogrupp 69 Övriga externa kostnader",
            "hinder": null,
        })
    );
    let result = browser
        .call(
            "/api/approve_forslag",
            json!({
                "id": setup.id,
                "forslag_id": first,
                "andringar": [{ "typ": "lagg_till", "nummer": 1000, "namn": "Påhittat" }],
            }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": {
            "text": "Förslaget från Claude Code (maya) är godkänt. 1 ändring är gjord.",
            "angra": first,
        } })
    );
    assert_eq!(
        setup
            .rows("SELECT namn FROM konto WHERE nummer IN (1000, 6995)")
            .await,
        ["Molntjänster"]
    );
    let page = page_json(&setup, &mut browser).await;
    assert_eq!(page["forslag"], json!([]));
    assert_eq!(page["beslutade"][0]["status"], json!("Godkant"));
    assert_eq!(page["beslutade"][0]["av"], json!("Anna Andersson"));
    assert_eq!(page["beslutade"][0]["angrabart"], json!(true));

    // Ångra.
    let result = browser
        .call(
            "/api/undo_forslag",
            json!({ "id": setup.id, "forslag_id": first }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": {
            "text": "Förslaget från Claude Code (maya) är ångrat. Kontona är som före förslaget.",
            "angra": null,
        } })
    );
    assert_eq!(
        setup
            .rows(
                "SELECT typ || ' ' || forslag_id FROM kontohandelse WHERE nummer = 6995 ORDER BY id"
            )
            .await,
        [format!("tillagt {first}"), format!("borttaget {first}")]
    );

    // Avvisa, och sedan godkänn på det avvisade: något har ändrats, och inget ändras.
    let second = propose(&setup, 1, program, &[(LaggTill, 6996, Some("Prov"))]).await;
    let result = browser
        .call(
            "/api/reject_forslag",
            json!({ "id": setup.id, "forslag_id": second }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": {
            "text": "Förslaget från Claude Code (maya) är avvisat. Inget har ändrats.",
            "angra": null,
        } })
    );
    let events = setup.events().await;
    for endpoint in ["approve_forslag", "reject_forslag", "undo_forslag"] {
        let result = browser
            .call(
                &format!("/api/{endpoint}"),
                json!({ "id": setup.id, "forslag_id": second }),
            )
            .await;
        assert_eq!(result, Ok(json!("Changed")), "{endpoint}");
    }
    assert_eq!(setup.events().await, events);
    assert!(
        setup
            .rows("SELECT namn FROM konto WHERE nummer = 6996")
            .await
            .is_empty()
    );

    // Ångra efter en ändring av kontot i webben: något har ändrats, och namnet står kvar.
    let third = propose(&setup, 1, program, &[(BytNamn, 1930, Some("Bank"))]).await;
    browser
        .call(
            "/api/approve_forslag",
            json!({ "id": setup.id, "forslag_id": third }),
        )
        .await
        .unwrap();
    setup
        .post(
            Some(&setup.token),
            "/kontoplan/konto/1930",
            &[("namn", "Huvudkonto"), ("aktiv", "1")],
        )
        .await;
    let page = page_json(&setup, &mut browser).await;
    assert_eq!(page["beslutade"][0]["id"], json!(third));
    assert_eq!(page["beslutade"][0]["angrabart"], json!(false));
    let events = setup.events().await;
    let result = browser
        .call(
            "/api/undo_forslag",
            json!({ "id": setup.id, "forslag_id": third }),
        )
        .await;
    assert_eq!(result, Ok(json!("Changed")));
    assert_eq!(setup.events().await, events);
    assert_eq!(
        setup
            .rows("SELECT namn FROM konto WHERE nummer = 1930")
            .await,
        ["Huvudkonto"]
    );

    // Loggen har godkänt, avvisat och ångrat med förslagets id, användaren och företaget.
    for (text, forslag_id) in [
        ("förslaget är godkänt", first),
        ("förslaget är ångrat", first),
        ("förslaget är avvisat", second),
    ] {
        let line = setup.server.wait_for_log(text);
        let line = if line.contains(&format!("forslag_id={forslag_id}")) {
            line
        } else {
            setup
                .server
                .log()
                .lines()
                .find(|line| {
                    line.contains(text) && line.contains(&format!("forslag_id={forslag_id}"))
                })
                .unwrap_or_else(|| panic!("{text} {forslag_id}"))
                .to_owned()
        };
        assert!(line.contains("user_id=1"), "{line}");
        assert!(
            line.contains(&format!("organisation_id={}", setup.id)),
            "{line}"
        );
    }

    // En annan användares tillgång, och ett program utan namn.
    session_for(&setup.server, 2).await;
    link_user(&setup, 2).await;
    let fourth = propose(&setup, 2, None, &[(LaggTill, 6997, Some("Prov"))]).await;
    let page = page_json(&setup, &mut browser).await;
    assert_eq!(page["forslag"][0]["id"], json!(fourth));
    assert_eq!(page["forslag"][0]["program"], json!("ett namnlöst program"));
    assert_eq!(
        page["forslag"][0]["genom"],
        json!("genom Användare 2s tillgång")
    );
    let result = browser
        .call(
            "/api/reject_forslag",
            json!({ "id": setup.id, "forslag_id": fourth }),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        json!({ "Done": {
            "text": "Förslaget från ett namnlöst program är avvisat. Inget har ändrats.",
            "angra": null,
        } })
    );

    // En annan användares företag ger samma fel som ett okänt, och inget ändras.
    let fifth = propose(&setup, 1, program, &[(LaggTill, 6998, Some("Prov"))]).await;
    // Kortet på företagets sida har raden om förslaget (krav W70).
    let html = setup.get("", None).await.text().await.unwrap();
    let link = tag(
        &html,
        &format!("href=\"{}\"", setup.path("/kontoplan#forslag")),
    );
    assert!(link.starts_with("<a "), "{link}");
    assert!(
        plain(&html).contains("1 förslag väntar på ditt godkännande."),
        "{html}"
    );
    let events = setup.events().await;
    let other = session_for(&setup.server, 3).await;
    let mut other = setup.browser(&other);
    for endpoint in ["approve_forslag", "reject_forslag", "undo_forslag"] {
        let path = format!("/api/{endpoint}");
        let theirs = other
            .call(&path, json!({ "id": setup.id, "forslag_id": fifth }))
            .await;
        let unknown = other
            .call(
                &path,
                json!({ "id": "V1StGXR8_Z5jdHi6B-myT", "forslag_id": fifth }),
            )
            .await;
        assert!(theirs.is_err(), "{endpoint}: {theirs:?}");
        assert_eq!(theirs, unknown, "{endpoint}");

        // Utan session 401, från en annan webbplats 403 och med en Bearer-token 401.
        let body = json!({ "id": setup.id, "forslag_id": fifth });
        let mut anonymous = Browser::new(&setup.server);
        let result = anonymous.call(&path, body.clone()).await;
        assert_eq!(result.unwrap_err().status, 401, "{endpoint}");
        let mut foreign = Browser::at(&setup.server.url(""), "https://example.com");
        foreign.cookie = Some(setup.token.clone());
        let result = foreign.call(&path, body.clone()).await;
        assert_eq!(result.unwrap_err().status, 403, "{endpoint}");
        let response = Browser::new(&setup.server)
            .request(reqwest::Method::POST, &path)
            .bearer_auth(&setup.token)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{endpoint}");
    }
    assert_eq!(setup.events().await, events);
    assert_eq!(
        setup
            .rows(&format!("SELECT status FROM forslag WHERE id = {fifth}"))
            .await,
        ["vantar"]
    );
}

/// Kopplar användaren till företaget med SQL, som `tests/mcp.rs` gör.
async fn link_user(setup: &Setup, user: i64) {
    maya_sql(
        setup,
        &format!(
            "INSERT INTO organisation_user (organisation_id, user_id, created_at)
             VALUES ('{}', {user}, '2026-12-20T12:00:00Z')",
            setup.id
        ),
    )
    .await;
}

async fn maya_sql(setup: &Setup, statement: &str) {
    let path = setup.server.data_dir.path().join("maya.db");
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    sqlx::query(sqlx::AssertSqlSafe(statement.to_owned()))
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
}

/// Punkt 12 i acceptanstestet i spec 006 (krav H5 och G5): med händelser och förslag i filen
/// misslyckas `DELETE FROM kontohandelse`, `DELETE FROM forslag` och
/// `UPDATE forslag SET status = 'vantar'` med fel från triggers, och inget ändras. Punkt 1 är
/// `step_5_file_is_migrated`.
#[tokio::test]
async fn acceptance_12_history_cannot_be_changed() {
    use maya_core::forslag::AndringTyp::LaggTill;

    let setup = Setup::created().await;
    let mut browser = setup.browser(&setup.token);
    let program = Some("Claude Code (maya)");
    // Ett förslag som godkänns och ångras, och ett som avvisas, som i punkt 10 och 11.
    let first = propose(
        &setup,
        1,
        program,
        &[(LaggTill, 6995, Some("Molntjänster"))],
    )
    .await;
    for endpoint in ["approve_forslag", "undo_forslag"] {
        browser
            .call(
                &format!("/api/{endpoint}"),
                json!({ "id": setup.id, "forslag_id": first }),
            )
            .await
            .unwrap();
    }
    let second = propose(
        &setup,
        1,
        program,
        &[(LaggTill, 6960, Some("Programvaror"))],
    )
    .await;
    browser
        .call(
            "/api/reject_forslag",
            json!({ "id": setup.id, "forslag_id": second }),
        )
        .await
        .unwrap();

    let state = || async {
        (
            setup
                .rows("SELECT typ FROM kontohandelse ORDER BY id")
                .await,
            setup
                .rows("SELECT id || ' ' || status FROM forslag ORDER BY id")
                .await,
        )
    };
    let before = state().await;
    assert_eq!(before.0.len(), 138, "{:?}", before.0);
    assert_eq!(
        before.1,
        [format!("{first} angrat"), format!("{second} avvisat")]
    );

    let path = setup
        .server
        .data_dir
        .path()
        .join(format!("org/{}.db", setup.id));
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    for (statement, message) in [
        (
            "DELETE FROM kontohandelse",
            "kontohandelse rows are never deleted",
        ),
        ("DELETE FROM forslag", "forslag rows are never deleted"),
        (
            "UPDATE forslag SET status = 'vantar'",
            "forslag.status goes from vantar to godkant or avvisat, and from godkant to angrat",
        ),
    ] {
        let error = sqlx::query(statement)
            .execute(&mut conn)
            .await
            .expect_err(statement);
        assert!(error.to_string().contains(message), "{statement}: {error}");
    }
    conn.close().await.unwrap();
    assert_eq!(state().await, before);
}
