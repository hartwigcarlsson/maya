//! Leverantörerna över det riktiga programmet (krav Q4 i spec 007).

mod common;

use std::path::Path;

use common::{
    Server, client_with, file_names, schema_version, session, session_for, sql, step_6_data_dir,
};
use maya_core::{
    Database,
    auth::{Clock, UserId},
    leverantor::{
        BetalkontoInput, Leverantorer, Sort, Uppgift, Uppgifter,
        forslag::{Avsandare, Forslag, NyKontoandring, NyttForslag},
    },
    organisation::OrganisationId,
};
use reqwest::{StatusCode, header};
use sqlx::{Column, Connection, Row, SqliteConnection, ValueRef};

/// Tabellerna i företagets fil från steg 3 till 6.
const TABLES: [&str; 10] = [
    "foretagsform",
    "forslag",
    "forslag_andring",
    "handelse",
    "konto",
    "kontogrupp",
    "kontohandelse",
    "kontoplan",
    "organisation",
    "rakenskapsar",
];

/// Alla rader i `tables`, med tabellens och kolumnernas namn, som text.
async fn all_rows(path: &Path, tables: &[&str]) -> Vec<String> {
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let mut all = Vec::new();
    for table in tables {
        let query = format!("SELECT * FROM {table} ORDER BY 1, 2");
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .fetch_all(&mut conn)
            .await
            .unwrap();
        for row in rows {
            let values: Vec<String> = row
                .columns()
                .iter()
                .map(|column| {
                    let index = column.ordinal();
                    let value = if row.try_get_raw(index).unwrap().is_null() {
                        "NULL".to_owned()
                    } else {
                        row.try_get_unchecked::<String, _>(index).unwrap()
                    };
                    format!("{}={value}", column.name())
                })
                .collect();
            all.push(format!("{table} {}", values.join(" ")));
        }
    }
    conn.close().await.unwrap();
    all
}

/// En fil från steg 6 får version 4 vid starten, med en kopia från före migrationen. Raderna i
/// alla tabeller från steg 3 till 6 är lika före och efter, och de nya tabellerna är tomma
/// (krav D30, Q4 och acceptanstestets punkt 1).
#[tokio::test]
async fn step_6_file_is_migrated() {
    let step6 = step_6_data_dir().await;
    let path = step6.data_dir.path().join(format!("org/{}.db", step6.id));
    assert_eq!(schema_version(&path).await, 3);
    let before = all_rows(&path, &TABLES).await;
    for table in TABLES {
        assert!(
            before
                .iter()
                .any(|row| row.starts_with(&format!("{table} "))),
            "{table} har inga rader"
        );
    }

    let server = Server::start_in(step6.data_dir, &[]);

    let data_dir = server.data_dir.path();
    assert_eq!(schema_version(&path).await, 4);
    let copies = file_names(&data_dir.join("kopior/org"));
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(
        copies[0].starts_with(&format!("{}.schema3.", step6.id)),
        "{copies:?}"
    );
    let copy = data_dir.join("kopior/org").join(&copies[0]);
    assert_eq!(schema_version(&copy).await, 3);
    assert_eq!(all_rows(&copy, &TABLES).await, before);
    assert_eq!(all_rows(&path, &TABLES).await, before);
    let new = [
        "leverantor",
        "leverantor_betalkonto",
        "leverantorforslag",
        "leverantorforslag_falt",
        "leverantorhandelse",
        "leverantorhandelse_falt",
    ];
    assert_eq!(all_rows(&path, &new).await, Vec::<String>::new());
}

// Sidorna, formulären utan JavaScript och loggen (krav Q4).

/// En server med användaren 1 med en session och Exempelbolaget AB, utan leverantörer.
struct Setup {
    server: Server,
    token: String,
    id: String,
}

impl Setup {
    async fn new() -> Self {
        Self::on(Server::start()).await
    }

    /// En server som loggar allt den kan.
    async fn traced() -> Self {
        let data_dir = tempfile::tempdir().unwrap();
        Self::on(Server::start_in(data_dir, &["--log-level", "trace"])).await
    }

    async fn on(server: Server) -> Self {
        let token = session(&server).await;
        let fields = [
            ("organisationsnummer", "556677-8899"),
            ("namn", "Exempelbolaget AB"),
        ];
        let response = post_form(&server, Some(&token), "/foretag/nytt", &fields, None).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let id = location(&response)
            .trim_start_matches("/foretag/")
            .to_owned();
        Self { server, token, id }
    }

    /// `/foretag/<id>` följt av `rest`.
    fn path(&self, rest: &str) -> String {
        format!("/foretag/{}{rest}", self.id)
    }

    async fn get(&self, rest: &str) -> reqwest::Response {
        get(&self.server, Some(&self.token), &self.path(rest)).await
    }

    /// Sidan som HTML, med 200.
    async fn page(&self, rest: &str) -> String {
        let response = self.get(rest).await;
        assert_eq!(response.status(), StatusCode::OK, "{rest}");
        response.text().await.unwrap()
    }

    /// POST till "Registrera leverantör".
    async fn register(&self, fields: &[(&str, &str)]) -> reqwest::Response {
        post_form(
            &self.server,
            Some(&self.token),
            &self.path(NY),
            fields,
            None,
        )
        .await
    }

    /// Formuläret som kommer tillbaka med fel.
    async fn rejected(&self, fields: &[(&str, &str)]) -> String {
        let response = self.register(fields).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.text().await.unwrap()
    }

    async fn leverantorer(&self) -> Vec<String> {
        let path = self
            .server
            .data_dir
            .path()
            .join(format!("org/{}.db", self.id));
        all_rows(&path, &["leverantor"]).await
    }

    /// Kärnan mot samma datakatalog, för det som sidorna inte kan än.
    async fn core(&self) -> (Leverantorer, UserId, OrganisationId) {
        let db = Database::open(self.server.data_dir.path()).await.unwrap();
        (
            Leverantorer::new(&db, Clock::default()),
            UserId(1),
            OrganisationId::parse(&self.id).unwrap(),
        )
    }
}

const LISTA: &str = "/leverantorer";
const NY: &str = "/leverantorer/ny";

async fn get(server: &Server, token: Option<&str>, path: &str) -> reqwest::Response {
    client_with(token)
        .get(server.url(path))
        .send()
        .await
        .unwrap()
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

fn location(response: &reqwest::Response) -> String {
    response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned()
}

/// Värdet i `Set-Cookie: maya_leverantor=…`.
fn notice_cookie(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with("maya_leverantor="))
        .map(str::to_owned)
}

fn decode(html: &str) -> String {
    html.replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace('\u{a0}', " ")
        .replace("&amp;", "&")
}

/// Texten utan taggar och kommentarer, med blanksteg i följd som ett.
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
    decode(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Sidans innehåll i `<main>` som text.
fn main_text(html: &str) -> String {
    let start = html.find("<main").expect("sidan har <main>");
    let end = html.find("</main>").expect("sidan har </main>");
    plain(&html[start..end])
}

/// Det som står mellan `<tag … id="id" …>` och `</tag>`.
fn inner<'a>(html: &'a str, id: &str, tag: &str) -> Option<&'a str> {
    let at = html.find(&format!("id=\"{id}\""))?;
    let rest = &html[at..];
    let start = rest.find('>')? + 1;
    let end = rest.find(&format!("</{tag}>"))?;
    Some(&rest[start..end])
}

/// Felet under fältet.
fn field_error(html: &str, field: &str) -> Option<String> {
    inner(html, &format!("{field}-error"), "p").map(plain)
}

/// Alla fel under fälten, i sidans ordning.
fn field_errors(html: &str) -> Vec<String> {
    html.split("class=\"m-field__error\"")
        .skip(1)
        .map(|rest| plain(&rest[rest.find('>').unwrap() + 1..rest.find("</p>").unwrap()]))
        .collect()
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

/// Attributet i taggen med `id`.
fn attribute(html: &str, id: &str, name: &str) -> Option<String> {
    let tag = tag(html, &format!(" id=\"{id}\""));
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let end = start + tag[start..].find('"')?;
    Some(decode(&tag[start..end]))
}

/// Värdet i det valda alternativet i listan med `id`.
fn selected(html: &str, id: &str) -> Vec<String> {
    inner(html, id, "select")
        .unwrap()
        .split("<option")
        .skip(1)
        .map(|rest| &rest[..rest.find('>').unwrap()])
        .filter(|option| option.contains(" selected"))
        .map(|option| {
            let start = option.find("value=\"").unwrap() + 7;
            option[start..start + option[start..].find('"').unwrap()].to_owned()
        })
        .collect()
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

/// Raderna i tabellen, med cellernas text.
fn rows(html: &str) -> Vec<Vec<String>> {
    let Some(start) = html.find("<tbody") else {
        return Vec::new();
    };
    let body = &html[start..html.find("</tbody>").unwrap()];
    body.split("<tr")
        .skip(1)
        .map(|row| {
            row.replace("</th>", "</td>")
                .split("</td>")
                .filter(|cell| cell.contains("<td") || cell.contains("<th"))
                .map(|cell| {
                    let at = cell.find("<td").or_else(|| cell.find("<th")).unwrap();
                    plain(&cell[at..])
                })
                .collect()
        })
        .collect()
}

fn names(html: &str) -> Vec<String> {
    rows(html)
        .into_iter()
        .map(|row| {
            let at = row[0].rfind(" Leverantör ").unwrap();
            row[0][..at].to_owned()
        })
        .collect()
}

/// Krav S34 och S35: vägarna kräver inloggning och koppling.
#[tokio::test]
async fn routes() {
    let setup = Setup::new().await;
    let server = &setup.server;
    let fields = [("namn", "Testleverantören AB"), ("land", "SE")];
    let pages = [LISTA, NY];

    for rest in pages {
        let response = get(server, None, &setup.path(rest)).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{rest}");
        assert!(location(&response).starts_with("/logga-in"), "{rest}");
        let response = post_form(server, None, &setup.path(rest), &fields, None).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{rest}");
        assert!(location(&response).starts_with("/logga-in"), "{rest}");
    }
    for rest in pages {
        assert_eq!(setup.get(rest).await.status(), StatusCode::OK, "{rest}");
    }

    // En annan användares företag, ett okänt id och ett som inte är ett id ger samma sida med 404.
    let other = session_for(server, 2).await;
    let paths = |rest: &str| {
        [
            setup.path(rest),
            format!("/foretag/V1StGXR8_Z5jdHi6B-myT{rest}"),
            format!("/foretag/inte-ett-id{rest}"),
        ]
    };
    for rest in pages {
        let mut seen = Vec::new();
        for path in paths(rest) {
            let response = get(server, Some(&other), &path).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            let html = response.text().await.unwrap();
            assert!(html.contains("Sidan finns inte"), "{path}: {html}");
            assert!(!html.contains("Exempelbolaget"), "{path}: {html}");
            seen.push(without_nonce(&html.replace(&path, "")));
        }
        assert_eq!(seen[0], seen[1], "{rest}");
        assert_eq!(seen[0], seen[2], "{rest}");
    }
    for path in paths(NY) {
        let response = post_form(server, Some(&other), &path, &fields, None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        let html = response.text().await.unwrap();
        assert!(html.contains("Sidan finns inte"), "{path}: {html}");
    }

    let response = post_form(
        server,
        Some(&setup.token),
        &setup.path(NY),
        &fields,
        Some("https://annan.example"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(setup.leverantorer().await, Vec::<String>::new());

    // Samma formulär från Maya sparas.
    let response = setup.register(&fields).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(setup.leverantorer().await.len(), 1);
}

/// Krav S36, W90 och W91: formuläret registrerar utan JavaScript, och felen står vid sina fält med
/// värdena kvar.
#[tokio::test]
async fn register_form() {
    let setup = Setup::new().await;

    let html = setup.page(NY).await;
    assert!(
        html.contains("<title>Registrera leverantör – Maya</title>"),
        "{html}"
    );
    assert_eq!(selected(&html, "land"), ["SE"]);
    assert_eq!(selected(&html, "sort"), [""]);
    assert_eq!(field_errors(&html), Vec::<String>::new());
    assert_eq!(
        attribute(&html, "namn", "aria-invalid").as_deref(),
        Some("false")
    );

    // Bara namn och land.
    let response = setup
        .register(&[("namn", "Kontorsgrossisten AB"), ("land", "SE")])
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), setup.path("/leverantorer/1"));
    let cookie = notice_cookie(&response).expect("svaret har cookien");
    assert!(
        cookie.starts_with(&format!("maya_leverantor={}.", setup.id)),
        "{cookie}"
    );
    assert!(
        cookie.contains("; HttpOnly; SameSite=Lax; Path=/; Max-Age=60"),
        "{cookie}"
    );

    // Allt ifyllt. Cookien har varken namnet eller numren.
    let response = setup
        .register(&[
            ("namn", "Anna Snickare"),
            ("land", "SE"),
            ("organisationsnummer", "811218-9876"),
            ("momsregistreringsnummer", "se 811218-9876 01"),
            ("betalningsvillkor", "45"),
            ("sort", "bankkonto"),
            ("clearingnummer", "6789"),
            ("nummer", "123 456 7"),
            ("bic", ""),
            ("epost", "anna@example.se"),
            ("adress", "Storgatan 1\r\nPort B"),
            ("postnummer", "111 22"),
            ("ort", "Stockholm"),
        ])
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), setup.path("/leverantorer/2"));
    let cookie = notice_cookie(&response).expect("svaret har cookien");
    let value = cookie
        .strip_prefix(&format!("maya_leverantor={}.", setup.id))
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    for part in [
        "Anna", "Snickare", "811218", "9876", "1234567", "6789", "45",
    ] {
        assert!(!value.contains(part), "{part}: {value}");
    }
    let sparade = setup.leverantorer().await;
    assert!(
        sparade[1].contains("SE811218987601") && sparade[1].contains("Storgatan 1\nPort B"),
        "{sparade:?}"
    );

    // Alla fel på en gång, med värdena, landet och sorten kvar.
    let lang = "x".repeat(201);
    let fields = [
        ("namn", "  "),
        ("land", "DE"),
        ("organisationsnummer", "1234567890123456789012345678901"),
        ("momsregistreringsnummer", "FR123"),
        ("betalningsvillkor", "366"),
        ("sort", "iban"),
        ("clearingnummer", "6789"),
        ("nummer", "DE89 3704 0044 0532 0130 01"),
        ("bic", "ABC"),
        ("epost", "inte en adress"),
        ("adress", lang.as_str()),
        ("postnummer", "123456789012345678901"),
        ("ort", &lang[..101]),
    ];
    let html = setup.rejected(&fields).await;
    let expected = [
        ("namn", "Skriv leverantörens namn."),
        (
            "organisationsnummer",
            "Organisationsnumret får vara högst 30 tecken.",
        ),
        (
            "momsregistreringsnummer",
            "Momsregistreringsnumret ska börja med DE.",
        ),
        (
            "betalningsvillkor",
            "Betalningsvillkoret ska vara 0–365 dagar.",
        ),
        ("clearingnummer", "Clearingnummer hör bara till bankkonto."),
        (
            "nummer",
            "IBAN stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        ("bic", "BIC ska ha 8 eller 11 bokstäver och siffror."),
        (
            "epost",
            "Skriv en e-postadress, till exempel anna@example.se.",
        ),
        ("adress", "Adressen får vara högst 200 tecken."),
        ("postnummer", "Postnumret får vara högst 20 tecken."),
        ("ort", "Orten får vara högst 100 tecken."),
    ];
    // Felen står i fältens ordning på sidan.
    assert_eq!(field_errors(&html), expected.map(|(_, text)| text));
    for (field, text) in expected {
        assert_eq!(field_error(&html, field).as_deref(), Some(text), "{field}");
        assert_eq!(
            attribute(&html, field, "aria-invalid").as_deref(),
            Some("true"),
            "{field}"
        );
        let described = attribute(&html, field, "aria-describedby").unwrap();
        assert!(
            described
                .split(' ')
                .any(|id| id == format!("{field}-error")),
            "{field}: {described}"
        );
    }
    for (field, value) in fields {
        match field {
            "land" | "sort" => assert_eq!(selected(&html, field), [value]),
            "adress" => assert_eq!(
                decode(inner(&html, field, "textarea").unwrap()).trim(),
                value
            ),
            _ => assert_eq!(attribute(&html, field, "value").as_deref(), Some(value)),
        }
    }
    // Sammanfattningen, med en länk till varje fält, och fokus på det första.
    assert!(
        main_text(&html).contains(
            "Elva uppgifter behöver rättas: Namn, Organisationsnummer, Momsregistreringsnummer, \
             Betalningsvillkor, Clearingnummer, Betalkontots nummer, BIC, E-postadress, Adress, \
             Postnummer och Ort."
        ),
        "{}",
        main_text(&html)
    );
    for (field, _) in expected {
        assert!(html.contains(&format!("href=\"#{field}\"")), "{field}");
    }
    assert!(tag(&html, " id=\"namn\"").contains(" autofocus"));
    assert_eq!(html.matches(" autofocus").count(), 1);

    // Ett enda fel ger ingen sammanfattning.
    let html = setup.rejected(&[("namn", ""), ("land", "SE")]).await;
    assert_eq!(field_errors(&html), ["Skriv leverantörens namn."]);
    assert!(!html.contains("behöver rättas"), "{html}");

    // Varje annat fel, ett i taget.
    let one = [
        (
            vec![("namn", lang.as_str())],
            "namn",
            "Namnet får vara högst 200 tecken.",
        ),
        (vec![("land", "XX")], "land", "Välj ett land i listan."),
        (
            vec![("organisationsnummer", "556677")],
            "organisationsnummer",
            "Organisationsnumret ska ha tio siffror.",
        ),
        (
            vec![("organisationsnummer", "556677-8898")],
            "organisationsnummer",
            "Organisationsnumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        (
            vec![("momsregistreringsnummer", "SE5566778899")],
            "momsregistreringsnummer",
            "Ett svenskt momsregistreringsnummer är SE följt av tolv siffror och slutar på 01.",
        ),
        (
            vec![("momsregistreringsnummer", "SE556677889801")],
            "momsregistreringsnummer",
            "Momsregistreringsnumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        (
            vec![("nummer", "991-2346")],
            "sort",
            "Välj sort för betalkontot.",
        ),
        (vec![("sort", "bankgiro")], "nummer", "Skriv numret."),
        (
            vec![("sort", "bankgiro"), ("nummer", "123")],
            "nummer",
            "Bankgironumret ska ha sju eller åtta siffror.",
        ),
        (
            vec![("sort", "bankgiro"), ("nummer", "991-2345")],
            "nummer",
            "Bankgironumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        (
            vec![("sort", "plusgiro"), ("nummer", "1")],
            "nummer",
            "Plusgironumret ska ha två till åtta siffror.",
        ),
        (
            vec![("sort", "plusgiro"), ("nummer", "28 65 43-5")],
            "nummer",
            "Plusgironumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
        (
            vec![("sort", "bankkonto"), ("nummer", "1234567")],
            "clearingnummer",
            "Skriv clearingnumret.",
        ),
        (
            vec![
                ("sort", "bankkonto"),
                ("clearingnummer", "123"),
                ("nummer", "1234567"),
            ],
            "clearingnummer",
            "Clearingnumret ska ha fyra siffror, eller fem om det börjar på 8.",
        ),
        (
            vec![
                ("sort", "bankkonto"),
                ("clearingnummer", "6789"),
                ("nummer", "1"),
            ],
            "nummer",
            "Bankkontonumret ska ha 2–10 siffror.",
        ),
        (
            vec![("sort", "iban"), ("nummer", "1234")],
            "nummer",
            "IBAN ska börja med två bokstäver och ha högst 34 tecken.",
        ),
        (
            vec![("sort", "iban"), ("nummer", "SE12 3456")],
            "nummer",
            "Ett svenskt IBAN har 24 tecken.",
        ),
        (
            vec![
                ("sort", "bankgiro"),
                ("nummer", "991-2346"),
                ("bic", "NDEASESS"),
            ],
            "bic",
            "BIC hör bara till IBAN.",
        ),
    ];
    for (fields, field, text) in one {
        let mut all = fields.clone();
        for (name, value) in [("namn", "Provet AB"), ("land", "SE")] {
            if !all.iter().any(|(key, _)| *key == name) {
                all.push((name, value));
            }
        }
        let html = setup.rejected(&all).await;
        assert_eq!(field_errors(&html), [text], "{fields:?}");
        assert_eq!(
            field_error(&html, field).as_deref(),
            Some(text),
            "{fields:?}"
        );
        assert!(
            tag(&html, &format!(" id=\"{field}\"")).contains(" autofocus"),
            "{field}"
        );
    }

    // Ett organisationsnummer som finns, först för en aktiv och sedan för en inaktiv leverantör.
    let anna = [
        ("namn", "Annas Snickeri"),
        ("land", "SE"),
        ("organisationsnummer", "8112189876"),
    ];
    let html = setup.rejected(&anna).await;
    assert_eq!(
        field_errors(&html),
        ["Anna Snickare har redan det organisationsnumret. Öppna leverantören"]
    );
    let error = inner(&html, "organisationsnummer-error", "p").unwrap();
    let href = format!("href=\"{}\"", setup.path("/leverantorer/2"));
    assert!(error.contains(&href), "{error}");
    let (core, user, id) = setup.core().await;
    core.set_aktiv(user, &id, 2, false).await.unwrap();
    let html = setup.rejected(&anna).await;
    assert_eq!(
        field_errors(&html),
        ["Anna Snickare har redan det organisationsnumret och är inaktiv. Öppna leverantören"]
    );
    assert!(
        inner(&html, "organisationsnummer-error", "p")
            .unwrap()
            .contains(&href)
    );

    // Inget av formulären med fel har sparat något.
    assert_eq!(setup.leverantorer().await.len(), 2);
}

/// Krav W101 och G16: `<textarea>` skrivs med escaping, så att adressen inte kan bli HTML, och
/// radbrytningarna är kvar.
#[tokio::test]
async fn address_is_escaped() {
    let setup = Setup::new().await;
    let scripts = |html: &str| html.matches("<script").count();
    let clean = setup.rejected(&[("namn", ""), ("land", "SE")]).await;

    let adress = "\r\n</textarea><script>alert(1)</script> & Co\r\n  &lt;b&gt; \"rad\" 3";
    let html = setup
        .rejected(&[("namn", ""), ("land", "SE"), ("adress", adress)])
        .await;

    assert_eq!(field_errors(&html), ["Skriv leverantörens namn."]);
    assert_eq!(html.matches("</textarea>").count(), 1, "{html}");
    assert_eq!(scripts(&html), scripts(&clean), "{html}");
    assert!(!html.contains("<script>alert"), "{html}");
    // Webbläsaren tar bort den första radbrytningen i `<textarea>`.
    let content = inner(&html, "adress", "textarea").unwrap();
    let value = decode(content.strip_prefix('\n').expect("en radbrytning först"));
    assert_eq!(value, adress.replace("\r\n", "\n"));
}

/// Tolv leverantörer, varav två inaktiva, registrerade med samma funktioner som formuläret.
async fn twelve(setup: &Setup) {
    let (core, user, id) = setup.core().await;
    let konto = |sort, nummer: &str| BetalkontoInput {
        sort: Some(sort),
        nummer: nummer.to_owned(),
        ..BetalkontoInput::default()
    };
    let bankgiro = || konto(Sort::Bankgiro, "991-2346");
    let all = [
        ("Östra Åkeriet AB", "SE", "", bankgiro()),
        (
            "Molnbolaget GmbH",
            "DE",
            "HRB 123456",
            konto(Sort::Iban, "DE89370400440532013000"),
        ),
        (
            "Anna Snickare",
            "SE",
            "811218-9876",
            konto(Sort::Plusgiro, "286543-4"),
        ),
        ("Åkes Bygg AB", "SE", "", BetalkontoInput::default()),
        ("Kontorsgrossisten AB", "SE", "556677-8899", bankgiro()),
        ("Ärlig Reklam AB", "SE", "", BetalkontoInput::default()),
        ("Moln & Regn AB", "SE", "", BetalkontoInput::default()),
        ("Zätas Zoo AB", "SE", "", BetalkontoInput::default()),
        ("Regnmoln AB", "SE", "", BetalkontoInput::default()),
        ("Byggtjänst AB", "SE", "", BetalkontoInput::default()),
        ("Molnfri Himmel AB", "SE", "", BetalkontoInput::default()),
        ("Cykelbud AB", "SE", "", BetalkontoInput::default()),
    ];
    for (namn, land, organisationsnummer, konto) in &all {
        let uppgifter = Uppgifter {
            namn: (*namn).to_owned(),
            land: (*land).to_owned(),
            organisationsnummer: (*organisationsnummer).to_owned(),
            ..Uppgifter::default()
        };
        core.register(user, &id, &uppgifter, konto).await.unwrap();
    }
    core.add_betalkonto(user, &id, 5, &konto(Sort::Bankgiro, "5555-5551"), true)
        .await
        .unwrap();
    // Leverantör 1 har två konton utöver det förvalda.
    for konto in [
        konto(Sort::Bankgiro, "5555-5551"),
        konto(Sort::Plusgiro, "28 65 43-4"),
    ] {
        core.add_betalkonto(user, &id, 1, &konto, false)
            .await
            .unwrap();
    }
    for nummer in [11, 12] {
        core.set_aktiv(user, &id, nummer, false).await.unwrap();
    }
}

/// Krav S37, W87 och W88: sökningen och "Visa inaktiva" i queryn.
#[tokio::test]
async fn filter_in_query() {
    let setup = Setup::new().await;
    let status = |html: &str| inner(html, "leverantorer-status", "p").map(plain);

    // Utan leverantörer: kortet i W88, utan sökning och tabell.
    let html = setup.page(LISTA).await;
    assert!(
        main_text(&html).contains(
            "Företaget har inga leverantörer i Maya än. Registrera den första för att ha den på \
             plats när leverantörsfakturor kommer i en senare version av Maya."
        ),
        "{html}"
    );
    assert!(
        !html.contains("role=\"search\"") && !html.contains("<table"),
        "{html}"
    );
    assert_eq!(status(&html), None);

    // En leverantör böjs, och ensam inaktiv likaså.
    let (core, user, id) = setup.core().await;
    let ensam = Uppgifter {
        namn: "Ensam AB".to_owned(),
        land: "SE".to_owned(),
        ..Uppgifter::default()
    };
    core.register(user, &id, &ensam, &BetalkontoInput::default())
        .await
        .unwrap();
    let html = setup.page(LISTA).await;
    assert_eq!(status(&html).as_deref(), Some("Visar 1 leverantör"));
    assert_eq!(rows(&html), [["Ensam AB Leverantör 1", "–", "–", ""]]);
    core.set_aktiv(user, &id, 1, false).await.unwrap();
    let html = setup.page(LISTA).await;
    assert_eq!(status(&html).as_deref(), Some("Visar 0 av 1 leverantör"));
    assert!(
        main_text(&html).contains("Den enda leverantören är inaktiv. Visa inaktiva"),
        "{html}"
    );

    // Bara inaktiva.
    core.register(
        user,
        &id,
        &Uppgifter {
            namn: "Andra AB".to_owned(),
            ..ensam
        },
        &BetalkontoInput::default(),
    )
    .await
    .unwrap();
    core.set_aktiv(user, &id, 2, false).await.unwrap();
    let html = setup.page(LISTA).await;
    assert!(
        main_text(&html).contains("Alla 2 leverantörer är inaktiva. Visa inaktiva"),
        "{html}"
    );
    let inaktiva = format!("href=\"{}\"", setup.path("/leverantorer?inaktiva=1"));
    assert!(html.contains(&inaktiva), "{html}");
    assert!(
        html.contains("role=\"search\"") && !html.contains("<table"),
        "{html}"
    );
    for nummer in [1, 2] {
        core.remove(user, &id, nummer).await.unwrap();
    }

    let setup = Setup::new().await;
    twelve(&setup).await;
    let html = setup.page("/leverantorer?inaktiva=1").await;
    assert!(
        html.contains("<title>Leverantörer – Exempelbolaget AB – Maya</title>"),
        "{html}"
    );
    assert_eq!(status(&html).as_deref(), Some("Visar 12 leverantörer"));
    // Svensk ordning: å, ä och ö sist.
    assert_eq!(
        names(&html),
        [
            "Anna Snickare",
            "Byggtjänst AB",
            "Cykelbud AB",
            "Kontorsgrossisten AB",
            "Moln & Regn AB",
            "Molnbolaget GmbH",
            "Molnfri Himmel AB",
            "Regnmoln AB",
            "Zätas Zoo AB",
            "Åkes Bygg AB",
            "Ärlig Reklam AB",
            "Östra Åkeriet AB"
        ]
    );
    let rader = rows(&html);
    assert_eq!(
        rader[0],
        [
            "Anna Snickare Leverantör 3",
            "811218-9876",
            "Plusgiro 28 65 43-4",
            ""
        ]
    );
    assert_eq!(rader[2], ["Cykelbud AB Leverantör 12", "–", "–", "Inaktiv"]);
    assert_eq!(
        rader[3],
        [
            "Kontorsgrossisten AB Leverantör 5",
            "556677-8899",
            "Bankgiro 5555-5551 1 konto till",
            ""
        ]
    );
    assert_eq!(
        rader[5],
        [
            "Molnbolaget GmbH Leverantör 2 · Tyskland",
            "HRB 123456",
            "IBAN DE89 3704 0044 0532 0130 00",
            ""
        ]
    );
    assert_eq!(rader[11][2], "Bankgiro 991-2346 2 konton till");
    assert!(
        html.contains(&format!("href=\"{}\"", setup.path("/leverantorer/12"))),
        "{html}"
    );

    // Sökningens fält, och filtret som visas i det.
    let html = setup.page("/leverantorer?sok=moln").await;
    assert_eq!(
        status(&html).as_deref(),
        Some("Visar 3 av 12 leverantörer Rensa sökningen")
    );
    assert_eq!(
        names(&html),
        ["Moln & Regn AB", "Molnbolaget GmbH", "Regnmoln AB"]
    );
    assert!(tag(&html, " id=\"leverantorer-status\"").contains("role=\"status\""));
    assert!(tag(&html, "role=\"search\"").starts_with("<form"));
    assert!(html.contains(">Sök leverantör</label>"), "{html}");
    let sok = tag(&html, " id=\"sok\"");
    for part in [
        "type=\"search\"",
        "placeholder=\"Namn eller nummer\"",
        "value=\"moln\"",
        "m-input--compact",
    ] {
        assert!(sok.contains(part), "{part}: {sok}");
    }
    assert!(!tag(&html, " id=\"inaktiva\"").contains(" checked"));
    // Med inaktiva följer valet med i "Rensa sökningen".
    let html = setup.page("/leverantorer?sok=moln&inaktiva=1").await;
    assert_eq!(
        status(&html).as_deref(),
        Some("Visar 4 av 12 leverantörer Rensa sökningen")
    );
    assert!(tag(&html, " id=\"inaktiva\"").contains(" checked"));
    assert!(html.contains(&inaktiva_link(&setup)), "{html}");
    // Skiftläget spelar ingen roll, och ett nummer går att skriva med eller utan skiljetecken.
    for (sok, antal) in [
        ("%C3%96STRA", 1),
        ("5566778899", 1),
        ("5555-5551", 2),
        ("de89+3704", 1),
    ] {
        let html = setup.page(&format!("/leverantorer?sok={sok}")).await;
        assert_eq!(rows(&html).len(), antal, "{sok}");
    }

    // Utan träffar.
    let html = setup.page("/leverantorer?sok=saknas&inaktiva=1").await;
    assert_eq!(
        status(&html).as_deref(),
        Some("Visar 0 av 12 leverantörer Rensa sökningen")
    );
    assert!(
        main_text(&html).contains("Inga leverantörer matchar sökningen. Visa alla leverantörer"),
        "{html}"
    );
    assert!(!html.contains("<table"), "{html}");
}

fn inaktiva_link(setup: &Setup) -> String {
    format!("href=\"{}\"", setup.path("/leverantorer?inaktiva=1"))
}

/// Krav W86: kortet "Leverantörer" på företagets sida.
#[tokio::test]
async fn card() {
    let setup = Setup::new().await;
    let card = |html: &str| {
        let at = html
            .find("aria-labelledby=\"leverantorer-heading\"")
            .expect("kortet finns");
        html[at..at + html[at..].find("</section>").unwrap()].to_owned()
    };

    // Rubriken, texten och knappen är egna block.
    let text = |card: &str| plain(&card[card.find('>').unwrap() + 1..].replace("</", " </"));

    let html = setup.page("").await;
    let kontoplan = html.find("aria-labelledby=\"kontoplan-heading\"").unwrap();
    let leverantorer = html
        .find("aria-labelledby=\"leverantorer-heading\"")
        .unwrap();
    assert!(kontoplan < leverantorer, "kortet står under Kontoplan");
    let tomt = card(&html);
    assert_eq!(
        text(&tomt),
        "Leverantörer Företaget har inga leverantörer i Maya än. Registrera leverantör"
    );
    let href = format!("href=\"{}\"", setup.path(NY));
    let knapp = tag(&tomt, &href);
    assert!(
        knapp.contains("class=\"m-button m-button--md m-button--primary\""),
        "{knapp}"
    );
    assert!(tomt.contains("width=\"18\""), "{tomt}");

    twelve(&setup).await;
    let kort = card(&setup.page("").await);
    assert_eq!(
        text(&kort),
        "Leverantörer 12 leverantörer, varav 2 inaktiva Visa leverantörer"
    );
    let knapp = tag(&kort, &format!("href=\"{}\"", setup.path(LISTA)));
    assert!(
        knapp.contains("class=\"m-button m-button--md m-button--secondary\""),
        "{knapp}"
    );

    // En inaktiv böjs, och utan inaktiva står bara antalet.
    let (core, user, id) = setup.core().await;
    core.set_aktiv(user, &id, 11, true).await.unwrap();
    assert!(text(&card(&setup.page("").await)).contains("12 leverantörer, varav 1 inaktiv Visa"));
    core.set_aktiv(user, &id, 12, true).await.unwrap();
    assert!(text(&card(&setup.page("").await)).contains("12 leverantörer Visa"));
}

/// Krav H8: registreringen loggas utan uppgifter om leverantören, också på nivån trace.
#[tokio::test]
async fn register_is_logged() {
    let mut setup = Setup::traced().await;
    let fields = [
        ("namn", "Namnet Qwertzu AB"),
        ("land", "SE"),
        ("organisationsnummer", "640823-3234"),
        ("momsregistreringsnummer", "SE640823323401"),
        ("betalningsvillkor", "273"),
        ("sort", "bankgiro"),
        ("nummer", "991-2346"),
        ("epost", "lkjhgf@example.se"),
        ("adress", "Gatan Asdfghj 1"),
        ("postnummer", "987 65"),
        ("ort", "Orten Poiuyt"),
    ];
    // Ett formulär med fel, ett som sparas, en dubblett och en sökning.
    let mut wrong = fields;
    wrong[7].1 = "lkjhgf";
    setup.rejected(&wrong).await;
    let response = setup.register(&fields).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let html = setup.rejected(&fields).await;
    assert!(html.contains("har redan det organisationsnumret"), "{html}");
    let html = setup.page("/leverantorer?sok=Qwertzu").await;
    assert_eq!(rows(&html).len(), 1);

    let line = setup.server.wait_for_log("typ=\"registrerad\"");
    for part in [
        "user_id=1".to_owned(),
        format!("organisation_id={}", setup.id),
        "nummer=1".to_owned(),
    ] {
        assert!(line.contains(&part), "{part}: {line}");
    }
    let log = setup.server.log();
    assert!(log.contains("TRACE"), "ingen rad på nivån trace");
    for secret in [
        "Qwertzu", "640823", "991-2346", "9912346", "lkjhgf", "Asdfghj", "987 65", "987+65",
        "Poiuyt",
    ] {
        let lines: Vec<_> = log.lines().filter(|line| line.contains(secret)).collect();
        assert!(lines.is_empty(), "{secret}: {lines:#?}");
    }
    println!("{line}");
}

// Leverantörens sida, ändringen, betalkontona och borttagningen (krav W92–W95, W99 och W106).

impl Setup {
    /// POST till `/foretag/<id>/leverantorer<rest>`, med svaret och cookien som en webbläsare
    /// skickar vidare till nästa sida.
    async fn post(&self, rest: &str, fields: &[(&str, &str)]) -> reqwest::Response {
        let path = self.path(&format!("/leverantorer{rest}"));
        post_form(&self.server, Some(&self.token), &path, fields, None).await
    }

    /// Skickar formuläret, följer omdirigeringen med cookien och svarar med adressen och sidan.
    async fn follow(&self, rest: &str, fields: &[(&str, &str)]) -> (String, String) {
        let response = self.post(rest, fields).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{rest}");
        let to = location(&response);
        let cookie = notice_cookie(&response).expect("svaret har cookien");
        let html = self.with_notice(&to, &cookie).await;
        (to, html)
    }

    /// Sidan med beskedet i cookien, som sidan tar bort.
    async fn with_notice(&self, path: &str, set_cookie: &str) -> String {
        let pair = set_cookie.split(';').next().unwrap();
        let response = client_with(None)
            .get(self.server.url(path))
            .header(
                header::COOKIE,
                format!("{}; {pair}", session_cookie(&self.token)),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let cleared = notice_cookie(&response).expect("cookien tas bort");
        assert!(cleared.contains("Max-Age=0"), "{cleared}");
        response.text().await.unwrap()
    }

    /// Leverantör 1, Kontorsgrossisten AB, med bankgirot 991-2346 och 30 dagar.
    async fn grossisten(&self) {
        let response = self.register(&GROSSISTEN).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
    }

    async fn events(&self) -> usize {
        let path = self
            .server
            .data_dir
            .path()
            .join(format!("org/{}.db", self.id));
        all_rows(&path, &["leverantorhandelse"]).await.len()
    }

    /// Fälten i "Ändra leverantör" som sidan har dem nu.
    async fn edit_fields(&self, nummer: i64) -> Vec<(String, String)> {
        form_fields(&self.page(&format!("/leverantorer/{nummer}/andra")).await)
    }

    /// Användare 2 blir också kopplad till företaget.
    async fn link(&self, user: i64) {
        let statement = format!(
            "INSERT INTO organisation_user (organisation_id, user_id, created_at)
             VALUES ('{}', {user}, '2026-12-20T12:00:00Z')",
            self.id
        );
        sql(
            self.server.data_dir.path(),
            Box::leak(statement.into_boxed_str()),
        )
        .await;
    }
}

const GROSSISTEN: [(&str, &str); 7] = [
    ("namn", "Kontorsgrossisten AB"),
    ("land", "SE"),
    ("organisationsnummer", "556677-8899"),
    ("betalningsvillkor", "30"),
    ("epost", "info@exempel.se"),
    ("sort", "bankgiro"),
    ("nummer", "991-2346"),
];

fn session_cookie(token: &str) -> String {
    format!("maya_session={token}")
}

/// Alla fält i formuläret för leverantören, med värdena på sidan.
fn form_fields(html: &str) -> Vec<(String, String)> {
    let mut fields = vec![("handelse".to_owned(), {
        let tag = tag(html, " name=\"handelse\"");
        let start = tag.find("value=\"").unwrap() + 7;
        tag[start..start + tag[start..].find('"').unwrap()].to_owned()
    })];
    for name in [
        "namn",
        "organisationsnummer",
        "momsregistreringsnummer",
        "betalningsvillkor",
        "epost",
        "postnummer",
        "ort",
    ] {
        let value = attribute(html, name, "value").unwrap_or_default();
        fields.push((name.to_owned(), value));
    }
    fields.push(("land".to_owned(), selected(html, "land").remove(0)));
    let adress = decode(inner(html, "adress", "textarea").unwrap());
    let adress = adress.strip_prefix('\n').unwrap_or(&adress);
    fields.push(("adress".to_owned(), adress.replace('\n', "\r\n")));
    fields
}

/// Fälten med några av värdena utbytta.
fn with<'a>(fields: &'a [(String, String)], new: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    fields
        .iter()
        .map(|(name, value)| {
            new.iter()
                .find(|(key, _)| key == name)
                .copied()
                .unwrap_or((name, value))
        })
        .collect()
}

/// Beskedet överst på sidan.
fn notice(html: &str) -> Option<String> {
    let at = html.find("class=\"m-notice")?;
    let rest = &html[at..];
    let start = rest.find('>')? + 1;
    Some(plain(&rest[start..rest.find("</div>")?]))
}

/// Raderna i tabellen med rubriken `heading`, med cellernas text.
fn table(html: &str, heading: &str) -> Vec<Vec<String>> {
    html.match_indices("<table")
        .map(|(at, _)| &html[at..at + html[at..].find("</table>").unwrap()])
        .find(|table| {
            let tag = &table[..table.find('>').unwrap()];
            tag.contains(&format!("aria-label=\"{heading}\""))
                || tag.contains(&format!("aria-labelledby=\"{heading}\""))
        })
        .map(|table| rows(&table.replace("<br", " <br")))
        .unwrap_or_default()
}

/// Händelserna i historiken utan tiden: raderna i "Händelse", och "Av".
fn history(html: &str) -> Vec<(Vec<String>, String)> {
    let at = html.find("aria-labelledby=\"historik-heading\"").unwrap();
    let body = &html[at..];
    let body = &body[body.find("<tbody").unwrap()..body.find("</tbody>").unwrap()];
    body.split("<tr")
        .skip(1)
        .map(|row| {
            let cells: Vec<&str> = row.split("<td").skip(1).collect();
            let texts = cells[0]
                .split("<div")
                .skip(1)
                .map(|line| plain(&line[line.find('>').unwrap() + 1..]))
                .collect();
            (
                texts,
                plain(&format!("<td{}", cells[1].replace("<span", " <span"))),
            )
        })
        .collect()
}

/// Knapparna "Gör till förvalt" och "Ta bort" för betalkontona: `aria-label` och betalkontots id.
fn konto_buttons(html: &str) -> Vec<(String, String)> {
    html.split("<form")
        .skip(1)
        .map(|form| &form[..form.find("</form>").unwrap()])
        .filter(|form| form.contains("name=\"betalkonto\""))
        .flat_map(|form| {
            let hidden = tag(form, "name=\"betalkonto\"");
            let start = hidden.find("value=\"").unwrap() + 7;
            let id = hidden[start..start + hidden[start..].find('"').unwrap()].to_owned();
            form.match_indices("aria-label=\"")
                .map(|(at, marker)| {
                    let rest = &form[at + marker.len()..];
                    (decode(&rest[..rest.find('"').unwrap()]), id.clone())
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn konto_id(html: &str, label: &str) -> String {
    konto_buttons(html)
        .into_iter()
        .find(|(name, _)| name == label)
        .unwrap_or_else(|| panic!("{label} finns inte: {:?}", konto_buttons(html)))
        .1
}

fn title(html: &str) -> &str {
    let start = html.find("<title>").unwrap() + 7;
    &html[start..start + html[start..].find("</title>").unwrap()]
}

/// Krav S34 och S35: leverantörens fyra sidor.
#[tokio::test]
async fn leverantor_routes() {
    let setup = Setup::new().await;
    setup.grossisten().await;
    let server = &setup.server;
    let before = (setup.leverantorer().await, setup.events().await);
    let other = session_for(server, 2).await;
    let fields = [
        ("namn", "Annat AB"),
        ("land", "SE"),
        ("handelse", "1"),
        ("handling", "inaktivera"),
        ("sort", "bankgiro"),
        ("nummer", "5555-5551"),
    ];
    for rest in ["", "/andra", "/betalkonto", "/ta-bort"] {
        let path = setup.path(&format!("/leverantorer/1{rest}"));
        let response = get(server, Some(&setup.token), &path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert!(
            response
                .text()
                .await
                .unwrap()
                .contains("Kontorsgrossisten AB")
        );

        for (token, path) in [
            (&other, path.clone()),
            (&setup.token, setup.path(&format!("/leverantorer/99{rest}"))),
            (
                &setup.token,
                setup.path(&format!("/leverantorer/abc{rest}")),
            ),
            (
                &setup.token,
                format!("/foretag/inte-ett-id/leverantorer/1{rest}"),
            ),
        ] {
            let response = get(server, Some(token), &path).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            let html = response.text().await.unwrap();
            assert!(html.contains("Sidan finns inte"), "{path}: {html}");
            assert!(!html.contains("Kontorsgrossisten"), "{path}: {html}");
        }

        let response = get(server, None, &path).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert!(location(&response).starts_with("/logga-in"), "{path}");
        let response = post_form(server, None, &path, &fields, None).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert!(location(&response).starts_with("/logga-in"), "{path}");
        let origin = Some("https://annan.example");
        let response = post_form(server, Some(&setup.token), &path, &fields, origin).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        let response = post_form(server, Some(&other), &path, &fields, None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!((setup.leverantorer().await, setup.events().await), before);
    // En handling som inte finns ändrar inget.
    let response = setup.post("/1", &[("handling", "nagot")]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!((setup.leverantorer().await, setup.events().await), before);
}

/// Krav V19 och W93: en gammal flik skriver inte över något.
#[tokio::test]
async fn change_from_old_tab() {
    let setup = Setup::new().await;
    setup.grossisten().await;
    let changed = |html: &str, field: &str| inner(html, &format!("{field}-andrat"), "p").map(plain);

    // Användaren har sidan öppen, och en annan användare ändrar tre uppgifter.
    let opened = setup.edit_fields(1).await;
    let other = session_for(&setup.server, 2).await;
    setup.link(2).await;
    let path = setup.path("/leverantorer/1/andra");
    let theirs = with(
        &opened,
        &[
            ("betalningsvillkor", "45"),
            ("epost", "ny@exempel.se"),
            ("ort", "Umeå"),
        ],
    );
    let response = post_form(&setup.server, Some(&other), &path, &theirs, None).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    // Under tiden inaktiveras den också, och betalkontona ändras.
    setup.post("/1", &[("handling", "inaktivera")]).await;
    let before = (setup.leverantorer().await, setup.events().await);

    let mine = with(
        &opened,
        &[
            ("namn", "Kontorsgrossisten Sverige AB"),
            ("epost", "min@exempel.se"),
        ],
    );
    let response = setup.post("/1/andra", &mine).await;
    assert_eq!(response.status(), StatusCode::OK);
    let html = response.text().await.unwrap();
    assert_eq!((setup.leverantorer().await, setup.events().await), before);
    assert_eq!(
        notice(&html).as_deref(),
        Some(
            "Användare 2 ändrade leverantören medan du hade sidan öppen, så inget sparades. \
             Tre fält är märkta nedan. Kontrollera dem och spara igen."
        )
    );
    assert!(tag(&html, "class=\"m-notice").contains("m-notice--danger"));
    let value = |field: &str| attribute(&html, field, "value").unwrap_or_default();
    // Bara den andra ändrade: det sparade värdet.
    assert_eq!(value("betalningsvillkor"), "45");
    assert_eq!(
        changed(&html, "betalningsvillkor").as_deref(),
        Some(
            "Ändrat av Användare 2 från 30 till 45 medan du hade sidan öppen. \
             Fältet har det sparade värdet."
        )
    );
    assert_eq!(value("ort"), "Umeå");
    assert_eq!(
        changed(&html, "ort").as_deref(),
        Some(
            "Ändrat av Användare 2 från tomt till Umeå medan du hade sidan öppen. \
             Fältet har det sparade värdet."
        )
    );
    // Båda ändrade: det egna värdet.
    assert_eq!(value("epost"), "min@exempel.se");
    assert_eq!(
        changed(&html, "epost").as_deref(),
        Some(
            "Du skrev min@exempel.se. Användare 2 ändrade samtidigt från info@exempel.se till \
             ny@exempel.se, som är det sparade värdet."
        )
    );
    // Bara användaren ändrade: det egna värdet utan text.
    assert_eq!(value("namn"), "Kontorsgrossisten Sverige AB");
    assert_eq!(changed(&html, "namn"), None);
    assert_eq!(html.matches("m-field__changed").count(), 3);
    let described = attribute(&html, "ort", "aria-describedby").unwrap();
    assert!(described.contains("ort-andrat"), "{described}");
    assert_eq!(field_errors(&html), Vec::<String>::new());

    // Nästa försök bär det nya händelse-id:t och sparar.
    let again = form_fields(&html);
    let again: Vec<_> = again
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let (to, html) = setup.follow("/1/andra", &again).await;
    assert_eq!(to, setup.path("/leverantorer/1"));
    assert_eq!(
        notice(&html).as_deref(),
        Some(
            "Leverantören är sparad. Namn ändrat från \"Kontorsgrossisten AB\" till \
             \"Kontorsgrossisten Sverige AB\". E-postadress ändrad från ny@exempel.se till \
             min@exempel.se."
        )
    );
    let row = &setup.leverantorer().await[0];
    for part in ["Umeå", "betalningsvillkor=45", "epost=min@exempel.se"] {
        assert!(row.contains(part), "{part}: {row}");
    }

    // Samma användare i ett annat fönster, som ändrar ett fält och tömmer ett.
    let opened = setup.edit_fields(1).await;
    let first = with(&opened, &[("betalningsvillkor", "20"), ("ort", "")]);
    assert_eq!(
        setup.post("/1/andra", &first).await.status(),
        StatusCode::SEE_OTHER
    );
    let second = with(&opened, &[("betalningsvillkor", ""), ("ort", "")]);
    let html = setup.post("/1/andra", &second).await.text().await.unwrap();
    assert_eq!(
        notice(&html).as_deref(),
        Some(
            "Du ändrade leverantören i ett annat fönster medan du hade sidan öppen, så inget \
             sparades. Ett fält är märkt nedan. Kontrollera det och spara igen."
        )
    );
    assert_eq!(
        changed(&html, "betalningsvillkor").as_deref(),
        Some(
            "Du tömde fältet. Anna Andersson ändrade samtidigt från 45 till 20, som är det \
             sparade värdet."
        )
    );
    // Båda tömde orten, så den har ingen text.
    assert_eq!(changed(&html, "ort"), None);

    // En inaktivering eller ett betalkonto under tiden hindrar inte.
    let opened = setup.edit_fields(1).await;
    setup.post("/1", &[("handling", "aktivera")]).await;
    let konto = [("sort", "plusgiro"), ("nummer", "28 65 43-4")];
    assert_eq!(
        setup.post("/1/betalkonto", &konto).await.status(),
        StatusCode::SEE_OTHER
    );
    let (_, html) = setup
        .follow("/1/andra", &with(&opened, &[("ort", "Luleå")]))
        .await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Leverantören är sparad. Ort tillagd: Luleå.")
    );

    // Ett händelse-id som inte hör till leverantören sparar inget.
    let events = setup.events().await;
    let opened = setup.edit_fields(1).await;
    for handelse in ["", "9999", "x"] {
        let fields = with(&opened, &[("handelse", handelse), ("ort", "Boden")]);
        let response = setup.post("/1/andra", &fields).await;
        assert_eq!(response.status(), StatusCode::OK);
        let html = response.text().await.unwrap();
        assert_eq!(
            notice(&html).as_deref(),
            Some(
                "Leverantören har ändrats sedan du öppnade sidan, så inget sparades. \
                 Kontrollera uppgifterna och spara igen."
            )
        );
    }
    assert_eq!(setup.events().await, events);

    // Felen i fälten står som i "Registrera leverantör", med händelse-id:t kvar.
    let fields = with(&opened, &[("namn", ""), ("betalningsvillkor", "400")]);
    let html = setup.post("/1/andra", &fields).await.text().await.unwrap();
    assert_eq!(
        field_errors(&html),
        [
            "Skriv leverantörens namn.",
            "Betalningsvillkoret ska vara 0–365 dagar."
        ]
    );
    assert_eq!(
        notice(&html).as_deref(),
        Some("Två uppgifter behöver rättas: Namn och Betalningsvillkor.")
    );
    assert_eq!(form_fields(&html)[0], opened[0]);

    // Den togs bort under tiden.
    let response = setup.post("/1/ta-bort", &[]).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let (to, html) = setup.follow("/1/andra", &with(&opened, &[])).await;
    assert_eq!(to, setup.path("/leverantorer"));
    assert_eq!(
        notice(&html).as_deref(),
        Some("Leverantör 1 finns inte längre.")
    );
}

/// Krav V24, W105 och W106: betalkontona läggs till, blir förvalda och tas bort.
#[tokio::test]
async fn betalkonto_forms() {
    let setup = Setup::new().await;
    setup
        .register(&[("namn", "Kontorsgrossisten AB"), ("land", "SE")])
        .await;

    // Det första kontot blir förvalt, så kryssrutan finns inte.
    let html = setup.page("/leverantorer/1/betalkonto").await;
    assert_eq!(title(&html), "Lägg till betalkonto – Maya");
    assert!(!html.contains("name=\"forvalt\""), "{html}");
    // Bara BIC är valfritt när betalkontot är hela formuläret.
    assert_eq!(html.matches("(valfritt)").count(), 1, "{html}");
    assert!(html.contains("Bara för bankkonto.") && html.contains("Bara för IBAN."));
    let (to, html) = setup
        .follow(
            "/1/betalkonto",
            &[("sort", "bankgiro"), ("nummer", "9912346")],
        )
        .await;
    assert_eq!(to, setup.path("/leverantorer/1"));
    assert_eq!(
        notice(&html).as_deref(),
        Some("Betalkonto tillagt: bankgiro 991-2346.")
    );
    // Det enda kontot går att ta bort.
    let labels = |html: &str| -> Vec<String> {
        konto_buttons(html)
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    };
    assert_eq!(labels(&html), ["Ta bort bankgiro 991-2346"]);
    let hint = "Gör ett annat konto till förvalt för att kunna ta bort det här.";
    assert!(!html.contains(hint), "{html}");

    // Fel vid fälten, med värdena kvar.
    let html = setup.page("/leverantorer/1/betalkonto").await;
    assert!(html.contains("name=\"forvalt\""), "{html}");
    for (fields, field, text) in [
        (
            vec![
                ("sort", "bankgiro"),
                ("nummer", "991-2346"),
                ("forvalt", "1"),
            ],
            "nummer",
            "Leverantören har redan det betalkontot.",
        ),
        (vec![], "sort", "Välj sort för betalkontot."),
        (
            vec![("sort", "bankgiro"), ("nummer", "991-2345")],
            "nummer",
            "Bankgironumret stämmer inte. Kontrollera siffrorna mot fakturan.",
        ),
    ] {
        let response = setup.post("/1/betalkonto", &fields).await;
        assert_eq!(response.status(), StatusCode::OK);
        let html = response.text().await.unwrap();
        assert_eq!(field_error(&html, field).as_deref(), Some(text), "{html}");
        assert!(tag(&html, &format!(" id=\"{field}\"")).contains(" autofocus"));
        let forvalt = fields.iter().any(|(name, _)| *name == "forvalt");
        assert_eq!(tag(&html, " id=\"forvalt\"").contains(" checked"), forvalt);
        if let Some((_, nummer)) = fields.iter().find(|(name, _)| *name == "nummer") {
            assert_eq!(
                attribute(&html, "nummer", "value").as_deref(),
                Some(*nummer)
            );
            assert_eq!(selected(&html, "sort"), ["bankgiro"]);
        }
    }

    let (_, html) = setup
        .follow(
            "/1/betalkonto",
            &[("sort", "bankgiro"), ("nummer", "5555-5551")],
        )
        .await;
    assert_eq!(
        table(&html, "Betalkonton"),
        [
            ["Bankgiro 991-2346", "Förvalt", ""],
            ["Bankgiro 5555-5551", "", "Gör till förvalt Ta bort"]
        ]
    );
    assert_eq!(
        labels(&html),
        [
            "Gör till förvalt: bankgiro 5555-5551",
            "Ta bort bankgiro 5555-5551"
        ]
    );
    assert!(html.contains(hint), "{html}");
    let old = konto_id(&html, "Ta bort bankgiro 5555-5551");

    // Det förvalda går inte att ta bort med en egen POST när det finns fler.
    let events = setup.events().await;
    let (_, html) = setup
        .follow("/1", &[("handling", "ta_bort"), ("betalkonto", "1")])
        .await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Det förvalda betalkontot är inte borttaget. Gör ett annat konto till förvalt först.")
    );
    assert_eq!(setup.events().await, events);

    let (_, html) = setup
        .follow("/1", &[("handling", "gor_forvalt"), ("betalkonto", &old)])
        .await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Förvalt betalkonto ändrat från bankgiro 991-2346 till bankgiro 5555-5551.")
    );
    // Det förvalda står först.
    assert_eq!(table(&html, "Betalkonton")[0][0], "Bankgiro 5555-5551");
    let first = konto_id(&html, "Ta bort bankgiro 991-2346");
    let (_, html) = setup
        .follow("/1", &[("handling", "ta_bort"), ("betalkonto", &first)])
        .await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Betalkonto borttaget: bankgiro 991-2346.")
    );

    // En gammal flik med kontot som är borta, också när ett nytt har kommit efteråt.
    let gone = "Betalkontot finns inte längre. Sidan är uppdaterad.";
    for handling in ["gor_forvalt", "ta_bort"] {
        let (_, html) = setup
            .follow("/1", &[("handling", handling), ("betalkonto", &first)])
            .await;
        assert_eq!(notice(&html).as_deref(), Some(gone));
    }
    let iban = [
        ("sort", "iban"),
        ("nummer", "DE89 3704 0044 0532 0130 00"),
        ("bic", "cobadeffxxx"),
        ("forvalt", "1"),
    ];
    let (_, html) = setup.follow("/1/betalkonto", &iban).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some(
            "Betalkonto tillagt: IBAN DE89 3704 0044 0532 0130 00. Förvalt betalkonto ändrat \
             från bankgiro 5555-5551 till IBAN DE89 3704 0044 0532 0130 00."
        )
    );
    let events = setup.events().await;
    for id in [first.as_str(), "", "x"] {
        let (_, html) = setup
            .follow("/1", &[("handling", "ta_bort"), ("betalkonto", id)])
            .await;
        assert_eq!(notice(&html).as_deref(), Some(gone), "{id}");
    }
    assert_eq!(setup.events().await, events);
    let html = setup.page("/leverantorer/1").await;
    assert_eq!(
        table(&html, "Betalkonton")[0],
        [
            "IBAN DE89 3704 0044 0532 0130 00 BIC COBADEFFXXX",
            "Förvalt",
            ""
        ]
    );
    assert_eq!(table(&html, "Betalkonton").len(), 2);
    assert!(html.contains(&format!(
        "href=\"{}\"",
        setup.path("/leverantorer/1/betalkonto")
    )));

    // Leverantören är borttagen i en annan flik.
    setup.post("/1/ta-bort", &[]).await;
    for (rest, fields) in [
        ("/1/betalkonto", iban.to_vec()),
        ("/1", vec![("handling", "ta_bort"), ("betalkonto", "1")]),
        ("/1", vec![("handling", "inaktivera")]),
        ("/1/ta-bort", vec![]),
    ] {
        let (to, html) = setup.follow(rest, &fields).await;
        assert_eq!(to, setup.path("/leverantorer"));
        assert_eq!(
            notice(&html).as_deref(),
            Some("Leverantör 1 finns inte längre.")
        );
    }
}

/// Krav W92, W95, W99 och H8: beskeden, inaktivera och ta bort, och loggen utan uppgifter.
#[tokio::test]
async fn changes_and_removal() {
    let mut setup = Setup::traced().await;
    setup
        .register(&[("namn", "Namnet Qwertzu AB"), ("land", "SE")])
        .await;

    let html = setup.page("/leverantorer/1/andra").await;
    assert_eq!(title(&html), "Ändra leverantör 1 Namnet Qwertzu AB – Maya");
    let text = main_text(&html);
    for part in [
        "Namnet Qwertzu AB · leverantör 1",
        "Betalkonton ändras på leverantörens sida.",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    for field in ["sort", "clearingnummer", "nummer", "bic", "forvalt"] {
        assert!(!html.contains(&format!(" name=\"{field}\"")), "{field}");
    }

    // Inget ändrat.
    let opened = setup.edit_fields(1).await;
    let events = setup.events().await;
    let (to, html) = setup.follow("/1/andra", &with(&opened, &[])).await;
    assert_eq!(to, setup.path("/leverantorer/1"));
    assert_eq!(notice(&html).as_deref(), Some("Inget ändrades."));
    assert_eq!(setup.events().await, events);

    // Ett personnummer står i beskedet men inte i cookien.
    let fields = with(&opened, &[("organisationsnummer", "640823-3234")]);
    let response = setup.post("/1/andra", &fields).await;
    let cookie = notice_cookie(&response).unwrap();
    assert!(
        !cookie.contains("640823") && !cookie.contains("3234"),
        "{cookie}"
    );
    let html = setup
        .with_notice(&setup.path("/leverantorer/1"), &cookie)
        .await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Leverantören är sparad. Organisationsnummer tillagt: 640823-3234.")
    );
    // Beskedet för en annan leverantör eller ett annat företag visas inte.
    let foreign = cookie.replace(&setup.id, "V1StGXR8_Z5jdHi6B-myT");
    let response = client_with(None)
        .get(setup.server.url(&setup.path("/leverantorer/1")))
        .header(
            header::COOKIE,
            format!(
                "{}; {}",
                session_cookie(&setup.token),
                foreign.split(';').next().unwrap()
            ),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(notice(&response.text().await.unwrap()), None);

    let opened = setup.edit_fields(1).await;
    let four = with(
        &opened,
        &[
            ("betalningsvillkor", "273"),
            ("epost", "lkjhgf@example.se"),
            ("adress", "Gatan Asdfghj 1"),
            ("ort", "Orten Poiuyt"),
        ],
    );
    let (_, html) = setup.follow("/1/andra", &four).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Leverantören är sparad. 4 uppgifter är ändrade, se historiken.")
    );
    let opened = setup.edit_fields(1).await;
    let one = with(&opened, &[("betalningsvillkor", "45")]);
    let (_, html) = setup.follow("/1/andra", &one).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Leverantören är sparad. Betalningsvillkor ändrat från 273 till 45 dagar.")
    );

    // Inaktivera och aktivera, två gånger var.
    let mut events = setup.events().await;
    for (handling, text, knapp) in [
        (
            "inaktivera",
            "Namnet Qwertzu AB är inaktiverad. Den visas när du väljer Visa inaktiva.",
            "Aktivera leverantör",
        ),
        (
            "aktivera",
            "Namnet Qwertzu AB är aktiv igen.",
            "Inaktivera leverantör",
        ),
    ] {
        events += 1;
        for _ in 0..2 {
            let (to, html) = setup.follow("/1", &[("handling", handling)]).await;
            assert_eq!(to, setup.path("/leverantorer/1"));
            assert_eq!(notice(&html).as_deref(), Some(text));
            assert_eq!(setup.events().await, events);
            assert!(main_text(&html).contains(knapp), "{knapp}");
            assert_eq!(
                html.contains("<span class=\"m-chip\">Inaktiv</span>"),
                handling == "inaktivera"
            );
        }
    }

    let html = setup.page("/leverantorer/1/ta-bort").await;
    assert_eq!(title(&html), "Ta bort Namnet Qwertzu AB? – Maya");
    let text = main_text(&html);
    assert!(
        text.contains(
            "Uppgifterna och historiken raderas och går inte att få tillbaka. Kvar blir att \
             leverantör 1 fanns och togs bort av dig. Vill du bara slippa se leverantören räcker \
             det att inaktivera den."
        ),
        "{text}"
    );
    let (to, html) = setup.follow("/1/ta-bort", &[]).await;
    assert_eq!(to, setup.path("/leverantorer"));
    assert_eq!(
        notice(&html).as_deref(),
        Some("Namnet Qwertzu AB är borttagen.")
    );
    let response = setup.get("/leverantorer/1").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let lines: Vec<String> = ["andrad", "inaktiverad", "aktiverad", "borttagen"]
        .into_iter()
        .map(|typ| setup.server.wait_for_log(&format!("typ=\"{typ}\"")))
        .collect();
    for line in &lines {
        for part in ["user_id=1", "organisation_id=", "nummer=1"] {
            assert!(line.contains(part), "{part}: {line}");
        }
    }
    let log = setup.server.log();
    assert_eq!(log.matches("typ=\"andrad\"").count(), 3);
    assert_eq!(log.matches("typ=\"inaktiverad\"").count(), 1);
    assert_eq!(log.matches("typ=\"borttagen\"").count(), 1);
    assert!(log.contains("TRACE"), "ingen rad på nivån trace");
    for secret in ["Qwertzu", "640823", "lkjhgf", "Asdfghj", "Poiuyt"] {
        let lines: Vec<_> = log.lines().filter(|line| line.contains(secret)).collect();
        assert!(lines.is_empty(), "{secret}: {lines:#?}");
    }
    println!("{}", lines.join("\n"));
}

/// Krav G16, W92, W95 och W99: ett namn kan inte bli HTML i titeln.
#[tokio::test]
async fn title_is_escaped() {
    const NAMN: &str = "</title><script>alert(1)</script> & Co";
    const ESCAPED: &str = "&lt;/title>&lt;script>alert(1)&lt;/script> &amp; Co";
    let setup = Setup::new().await;
    let fields = [("organisationsnummer", "559999-0008"), ("namn", NAMN)];
    let response = post_form(
        &setup.server,
        Some(&setup.token),
        "/foretag/nytt",
        &fields,
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let foretag = location(&response);
    let post = async |path: String, fields: &[(&str, &str)]| {
        let response = post_form(&setup.server, Some(&setup.token), &path, fields, None).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
    };
    post(format!("{foretag}/kontoplan/ny"), &[]).await;
    post(
        format!("{foretag}/kontoplan/nytt-konto"),
        &[("nummer", "6995"), ("namn", NAMN)],
    )
    .await;
    post(
        format!("{foretag}/leverantorer/ny"),
        &[("namn", NAMN), ("land", "SE")],
    )
    .await;

    for (rest, expected) in [
        ("", format!("{ESCAPED} – Maya")),
        ("/kontoplan", format!("Kontoplan – {ESCAPED} – Maya")),
        (
            "/kontoplan/konto/6995",
            format!("Konto 6995 {ESCAPED} – Maya"),
        ),
        ("/leverantorer", format!("Leverantörer – {ESCAPED} – Maya")),
        ("/leverantorer/1", format!("Leverantör 1 {ESCAPED} – Maya")),
        (
            "/leverantorer/1/andra",
            format!("Ändra leverantör 1 {ESCAPED} – Maya"),
        ),
        (
            "/leverantorer/1/ta-bort",
            format!("Ta bort {ESCAPED}? – Maya"),
        ),
    ] {
        let path = format!("{foretag}{rest}");
        let response = get(&setup.server, Some(&setup.token), &path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let html = response.text().await.unwrap();
        assert_eq!(title(&html), expected, "{rest}");
        assert_eq!(html.matches("</title>").count(), 1, "{rest}");
        assert!(!html.contains("<script>alert"), "{rest}");
    }
}

/// Krav V20, W90 och W92: beskedet efter registreringen.
#[tokio::test]
async fn registered_notice() {
    let setup = Setup::new().await;
    let (_, html) = setup.follow("/ny", &GROSSISTEN).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Kontorsgrossisten AB är registrerad som leverantör 1. Registrera en leverantör till")
    );
    let (to, html) = setup
        .follow("/ny", &[("namn", "KONTORSGROSSISTEN ab"), ("land", "NO")])
        .await;
    assert_eq!(to, setup.path("/leverantorer/2"));
    assert_eq!(title(&html), "Leverantör 2 KONTORSGROSSISTEN ab – Maya");
    assert_eq!(
        notice(&html).as_deref(),
        Some(
            "KONTORSGROSSISTEN ab är registrerad som leverantör 2. Leverantör 1 har samma namn. \
             Registrera en leverantör till"
        )
    );
    let at = html.find("class=\"m-notice").unwrap();
    let ruta = &html[at..at + html[at..].find("</div>").unwrap()];
    for rest in [NY, "/leverantorer/1"] {
        let href = format!("href=\"{}\"", setup.path(rest));
        assert!(ruta.contains(&href), "{href}: {ruta}");
    }
    let text = main_text(&html);
    let day = table(&html, "historik-heading")[0][0][..10].to_owned();
    for part in [
        format!("Leverantör 2 · registrerad {day} av Anna Andersson"),
        "Inga betalkonton.".to_owned(),
        "Land Norge".to_owned(),
    ] {
        assert!(text.contains(&part), "{part}: {text}");
    }
    assert!(!text.contains("Organisationsnummer"), "{text}");
    assert_eq!(
        attribute(&html, "page-heading", "tabindex").as_deref(),
        Some("-1")
    );
    // Utan cookien är beskedet borta.
    let html = setup.page("/leverantorer/2").await;
    assert_eq!(notice(&html), None);
}

/// Krav W94 och H7: varje text i historiken, och svensk tid.
#[tokio::test]
async fn history_texts() {
    let setup = Setup::new().await;
    let (_, user, id) = setup.core().await;
    let db = Database::open(setup.server.data_dir.path()).await.unwrap();
    // Klockan går, men dagen är flyttad.
    let day = |day: &str| Clock::default().moved_to(day.parse().unwrap());
    let core = Leverantorer::new(&db, day("2026-07-20"));
    let uppgifter = Uppgifter {
        namn: "A".to_owned(),
        land: "SE".to_owned(),
        betalningsvillkor: "30".to_owned(),
        epost: "info@exempel.se".to_owned(),
        ..Uppgifter::default()
    };
    let konto = |sort, nummer: &str| BetalkontoInput {
        sort: Some(sort),
        nummer: nummer.to_owned(),
        ..BetalkontoInput::default()
    };
    let bankgiro = konto(Sort::Bankgiro, "991-2346");
    core.register(user, &id, &uppgifter, &bankgiro)
        .await
        .unwrap();

    let core = Leverantorer::new(&db, day("2026-12-25"));
    let senaste = async || core.leverantor(user, &id, 1).await.unwrap().historik[0].id;
    let ny = Uppgifter {
        namn: "B".to_owned(),
        land: "DE".to_owned(),
        betalningsvillkor: "45".to_owned(),
        adress: "Gatan 1\nPort B".to_owned(),
        ..uppgifter.clone()
    };
    let ny = Uppgifter {
        epost: String::new(),
        ..ny
    };
    core.change(user, &id, 1, senaste().await, &ny)
        .await
        .unwrap();
    let en_dag = Uppgifter {
        betalningsvillkor: "1".to_owned(),
        adress: "Gatan 2".to_owned(),
        ..ny.clone()
    };
    core.change(user, &id, 1, senaste().await, &en_dag)
        .await
        .unwrap();
    let tom = Uppgifter {
        betalningsvillkor: String::new(),
        ..en_dag.clone()
    };
    core.change(user, &id, 1, senaste().await, &tom)
        .await
        .unwrap();
    core.add_betalkonto(user, &id, 1, &konto(Sort::Bankgiro, "5555-5551"), false)
        .await
        .unwrap();
    core.set_forvalt(user, &id, 1, 2).await.unwrap();
    core.remove_betalkonto(user, &id, 1, 1).await.unwrap();
    core.set_aktiv(user, &id, 1, false).await.unwrap();
    core.set_aktiv(user, &id, 1, true).await.unwrap();
    let forslag = Forslag::new(&db, day("2026-12-26"));
    for (program, ort) in [(Some("Claude Code (maya)"), "Berlin"), (None, "Bonn")] {
        let avsandare = Avsandare {
            grant_id: 1,
            client_id: "testklient".to_owned(),
            client_name: program.map(str::to_owned),
        };
        let nytt = NyttForslag {
            motivering: "Orten står på fakturan.".to_owned(),
            nummer: Some(1),
            uppgifter: [(Uppgift::Ort, ort.to_owned())].into(),
            betalkonton: Vec::new(),
        };
        let sparat = forslag.create(user, &id, &nytt, &avsandare).await.unwrap();
        forslag.approve(user, &id, sparat.id).await.unwrap();
    }

    let html = setup.page("/leverantorer/1").await;
    let anna = "Anna Andersson";
    let rows: Vec<(Vec<String>, String)> = history(&html);
    let expected: [(&[&str], &str); 11] = [
        (
            &["Ort ändrad från Berlin till Bonn"],
            "Anna Andersson från förslag av ett namnlöst program",
        ),
        (
            &["Ort tillagd: Berlin"],
            "Anna Andersson från förslag av Claude Code (maya)",
        ),
        (&["Aktiverad"], anna),
        (&["Inaktiverad"], anna),
        (&["Betalkonto borttaget: bankgiro 991-2346"], anna),
        (
            &["Förvalt betalkonto ändrat från bankgiro 991-2346 till bankgiro 5555-5551"],
            anna,
        ),
        (&["Betalkonto tillagt: bankgiro 5555-5551"], anna),
        (&["Betalningsvillkor borttaget, var 1 dag"], anna),
        (
            &[
                "Adress ändrad från Gatan 1, Port B till Gatan 2",
                "Betalningsvillkor ändrat från 45 till 1 dag",
            ],
            anna,
        ),
        (
            &[
                "Namn ändrat från \"A\" till \"B\"",
                "Land ändrat från Sverige till Tyskland",
                "Adress tillagd: Gatan 1, Port B",
                "E-postadress borttagen, var info@exempel.se",
                "Betalningsvillkor ändrat från 30 till 45 dagar",
            ],
            anna,
        ),
        (&["Registrerad"], anna),
    ];
    let expected = expected.map(|(texts, av)| {
        let texts: Vec<String> = texts.iter().map(|text| (*text).to_owned()).collect();
        (texts, av.to_owned())
    });
    assert_eq!(rows, expected);
    // Sommartid och vintertid: två timmar och en timme före UTC, som händelsen är sparad med.
    let path = setup
        .server
        .data_dir
        .path()
        .join(format!("org/{}.db", setup.id));
    let sparade = all_rows(&path, &["leverantorhandelse"]).await;
    let tider = table(&html, "historik-heading");
    for (rad, sparad, dag, timmar) in [
        (&tider[10][0], &sparade[0], "2026-07-20", 2),
        (&tider[9][0], &sparade[1], "2026-12-25", 1),
    ] {
        let utc = &sparad[sparad.find(" at=").unwrap() + 4..];
        let utc_timme: u32 = utc[11..13].parse().unwrap();
        let vantat = format!("{dag} {:02}:{}", (utc_timme + timmar) % 24, &utc[14..16]);
        assert_eq!(*rad, vantat, "{utc}");
        println!("{} UTC visas som {rad}", &utc[..16]);
    }
    assert!(main_text(&html).contains("Leverantör 1 · registrerad 2026-07-20 av Anna Andersson"));
}

// Förslagen från AI-klienter (krav W86, W87, W92, W102–W104 och S38).

/// Programmet i förslagen, och tillgångens id.
const PROGRAM: &str = "Claude Code (maya)";
const GRANT_ID: i64 = 77;
const REDAN_BESLUTAT: &str = "Förslaget har redan beslutats. Sidan är uppdaterad.";

impl Setup {
    /// Sparar ett förslag, som `propose_leverantor` gör, och svarar med id:t.
    async fn foresla(&self, nytt: NyttForslag) -> i64 {
        let (_, user, id) = self.core().await;
        let db = Database::open(self.server.data_dir.path()).await.unwrap();
        let avsandare = Avsandare {
            grant_id: GRANT_ID,
            client_id: "testklient".to_owned(),
            client_name: Some(PROGRAM.to_owned()),
        };
        Forslag::new(&db, Clock::default())
            .create(user, &id, &nytt, &avsandare)
            .await
            .unwrap()
            .id
    }

    /// Skickar beslutet och svarar med listan och beskedet på den.
    async fn besluta(&self, handling: &str, forslag: i64) -> (String, String) {
        let forslag = forslag.to_string();
        let fields = [("handling", handling), ("forslag", forslag.as_str())];
        let (to, html) = self.follow("", &fields).await;
        assert_eq!(to, self.path(LISTA));
        let besked = notice(&html).expect("listan har beskedet");
        (html, besked)
    }

    /// Alla rader om leverantörerna och förslagen.
    async fn allt(&self) -> Vec<String> {
        let path = self
            .server
            .data_dir
            .path()
            .join(format!("org/{}.db", self.id));
        let tables = [
            "leverantor",
            "leverantor_betalkonto",
            "leverantorforslag",
            "leverantorforslag_falt",
            "leverantorhandelse",
        ];
        all_rows(&path, &tables).await
    }
}

/// Ett förslag om en ny leverantör, eller om att ändra leverantören `nummer`.
fn forslag<const N: usize>(
    nummer: Option<i64>,
    uppgifter: [(Uppgift, &str); N],
    betalkonton: Vec<NyKontoandring>,
) -> NyttForslag {
    NyttForslag {
        motivering: "Uppgifterna står på fakturan.".to_owned(),
        nummer,
        uppgifter: uppgifter
            .into_iter()
            .map(|(uppgift, text)| (uppgift, text.to_owned()))
            .collect(),
        betalkonton,
    }
}

fn konto(sort: Sort, nummer: &str) -> BetalkontoInput {
    BetalkontoInput {
        sort: Some(sort),
        nummer: nummer.to_owned(),
        ..BetalkontoInput::default()
    }
}

fn lagg_till(sort: Sort, nummer: &str, forvalt: bool) -> NyKontoandring {
    NyKontoandring::LaggTill {
        konto: konto(sort, nummer),
        forvalt,
    }
}

/// Elementet med `id` som HTML, till och med sluttaggen.
fn element<'a>(html: &'a str, id: &str, end: &str) -> &'a str {
    let at = html
        .find(&format!(" id=\"{id}\""))
        .unwrap_or_else(|| panic!("{id} finns inte:\n{html}"));
    let start = html[..at].rfind('<').unwrap();
    &html[start..at + html[at..].find(end).unwrap()]
}

/// Kortet för ett förslag som väntar.
fn kort(html: &str, id: i64) -> &str {
    element(html, &format!("forslag-{id}"), "</article>")
}

/// Raden för ett förslag under "Beslutade förslag".
fn beslutat(html: &str, id: i64) -> &str {
    element(html, &format!("beslutat-{id}"), "</li>")
}

/// Om elementet med `id` är inaktivt, och texten som `aria-describedby` pekar på.
fn knapp(html: &str, id: &str) -> (bool, Option<String>) {
    let tag = tag(html, &format!(" id=\"{id}\""));
    let hint = attribute(html, id, "aria-describedby")
        .map(|hint| plain(element(html, &hint, "</").rsplit_once('>').unwrap().1));
    (tag.contains(" disabled"), hint)
}

/// Krav S36, S38, G16, H8 och W102–W104: besluten är vanliga POST med bara förslagets id.
#[tokio::test]
async fn forslag_forms() {
    let mut setup = Setup::traced().await;
    setup.grossisten().await;

    let id = setup
        .foresla(NyttForslag {
            motivering: "Zyxwvut <b>fet</b>\nFakturan 4711.".to_owned(),
            ..forslag(
                None,
                [
                    (Uppgift::Namn, "Snabbfrakt Qwertzu AB"),
                    (Uppgift::Land, "SE"),
                    (Uppgift::Organisationsnummer, "640823-3234"),
                    (Uppgift::Adress, "Asdfghj <b>fet</b> 1\nPort B"),
                    (Uppgift::Betalningsvillkor, "30"),
                ],
                vec![lagg_till(Sort::Bankgiro, "5555-5551", false)],
            )
        })
        .await;
    let html = setup.page(LISTA).await;
    assert_eq!(
        inner(&html, "forslag-heading", "h2").map(plain).as_deref(),
        Some("1 förslag väntar på ditt godkännande")
    );
    let text = main_text(&html);
    assert!(
        text.contains(
            "Förslagen kommer från AI-klienter. Inget i leverantörsregistret ändras förrän du \
             har godkänt."
        ),
        "{text}"
    );
    let card = kort(&html, id);
    let text = plain(&card.replace("</", " </"));
    for part in [
        "Förslag från Claude Code (maya)",
        "genom din tillgång",
        "Programmets motivering",
        "Zyxwvut <b>fet</b> Fakturan 4711.",
        "Registrera ny leverantör",
        "Förslaget ändrar vart pengar kan betalas. Jämför numret med fakturan, och kontakta \
         leverantören på ett sätt du redan känner till om det är nytt.",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(!html.contains("<b>"), "programmets text är HTML");
    assert_eq!(
        table(&html, &format!("forslag-{id}-rubrik")),
        [
            ["Namn", "Snabbfrakt Qwertzu AB"],
            ["Land", "Sverige"],
            ["Organisationsnummer", "640823-3234"],
            ["Adress", "Asdfghj <b>fet</b> 1 Port B"],
            ["Betalningsvillkor", "30 dagar"],
            ["Nytt betalkonto", "Bankgiro 5555-5551Blir förvalt"],
        ]
    );
    assert!(!text.contains("I dag"), "{text}");
    assert_eq!(knapp(card, &format!("forslag-{id}-godkann")), (false, None));
    // Kortet skickar bara förslagets id.
    let fields: Vec<_> = card
        .match_indices(" name=\"")
        .map(|(at, marker)| card[at + marker.len()..].split('"').next().unwrap())
        .collect();
    assert_eq!(fields, ["forslag", "handling", "handling"]);

    // Extra fält ändrar inget i utfallet, och cookien har inga uppgifter.
    let forslag_id = id.to_string();
    let fields = [
        ("handling", "godkann"),
        ("forslag", forslag_id.as_str()),
        ("namn", "Annat namn AB"),
        ("nummer", "9"),
        ("organisationsnummer", "556677-8899"),
    ];
    let response = setup.post("", &fields).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), setup.path(LISTA));
    let cookie = notice_cookie(&response).unwrap();
    assert!(
        cookie.starts_with(&format!(
            "maya_leverantor={}.forslag-godkant.{id};",
            setup.id
        )),
        "{cookie}"
    );
    let html = setup.with_notice(&setup.path(LISTA), &cookie).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some(
            "Förslaget från Claude Code (maya) är godkänt. Snabbfrakt Qwertzu AB är registrerad \
             som leverantör 2. Ångra"
        )
    );
    // Beskedet får fokus, också utan JavaScript.
    let besked = tag(&html, " id=\"forslag-besked\"");
    assert!(
        besked.contains("autofocus") && besked.contains("tabindex=\"-1\""),
        "{besked}"
    );
    assert!(!html.contains(" id=\"forslag\""), "sektionen finns kvar");
    let li = plain(&beslutat(&html, id).replace("</", " </"));
    for part in [
        "Claude Code (maya)",
        "Godkänt",
        "Anna Andersson",
        "Ångra tar bort leverantören.",
    ] {
        assert!(li.contains(part), "{part}: {li}");
    }
    let saved = setup.leverantorer().await;
    assert_eq!(saved.len(), 2);
    assert!(
        saved[1].contains("nummer=2 namn=Snabbfrakt Qwertzu AB"),
        "{saved:?}"
    );
    let html = setup.page("/leverantorer/2").await;
    assert_eq!(
        history(&html),
        [(
            vec!["Registrerad".to_owned()],
            "Anna Andersson från förslag av Claude Code (maya)".to_owned()
        )]
    );

    // Ett förslag som redan är beslutat.
    let before = setup.allt().await;
    for handling in ["godkann", "avvisa"] {
        let (_, besked) = setup.besluta(handling, id).await;
        assert_eq!(besked, REDAN_BESLUTAT, "{handling}");
    }
    assert_eq!(setup.allt().await, before);

    let (html, besked) = setup.besluta("angra", id).await;
    assert_eq!(besked, "Förslaget från Claude Code (maya) är ångrat.");
    let li = plain(&beslutat(&html, id).replace("</", " </"));
    assert!(li.contains("Uppgifterna är raderade."), "{li}");
    assert!(li.contains("Ångrat"), "{li}");
    assert!(!html.contains("Qwertzu"), "uppgifterna finns kvar");
    assert_eq!(setup.leverantorer().await.len(), 1);
    let (_, besked) = setup.besluta("angra", id).await;
    assert_eq!(besked, REDAN_BESLUTAT);

    // Avvisa en registrering, och godkänn och ångra en ändring med ett nytt förvalt betalkonto.
    let avvisat = setup
        .foresla(forslag(
            None,
            [
                (Uppgift::Namn, "Avvisade Qwertzu AB"),
                (Uppgift::Land, "DE"),
            ],
            Vec::new(),
        ))
        .await;
    let html = setup.page(LISTA).await;
    assert!(!main_text(&html).contains("vart pengar kan betalas"));
    let (html, besked) = setup.besluta("avvisa", avvisat).await;
    assert_eq!(
        besked,
        "Förslaget från Claude Code (maya) är avvisat. Inget har ändrats."
    );
    let li = plain(&beslutat(&html, avvisat).replace("</", " </"));
    assert!(
        li.contains("Avvisat") && li.contains("Uppgifterna är raderade."),
        "{li}"
    );
    assert!(!html.contains("beslutat-2-angra"), "{html}");

    let original = setup.leverantorer().await;
    let andring = setup
        .foresla(forslag(
            Some(1),
            [(Uppgift::Betalningsvillkor, "60"), (Uppgift::Epost, "")],
            vec![
                lagg_till(Sort::Bankgiro, "5555-5551", true),
                NyKontoandring::TaBort(1),
            ],
        ))
        .await;
    let html = setup.page(LISTA).await;
    let card = kort(&html, andring);
    assert!(
        plain(card).contains("Ändra leverantör 1 Kontorsgrossisten AB"),
        "{card}"
    );
    assert!(card.contains(&format!("href=\"{}\"", setup.path("/leverantorer/1"))));
    assert!(plain(card).contains("vart pengar kan betalas"));
    let rader = [
        ["E-postadress", "info@exempel.se", "Tas bort"],
        ["Betalningsvillkor", "30 dagar", "60 dagar"],
        ["Nytt betalkonto", "–", "Bankgiro 5555-5551"],
        [
            "Förvalt betalkonto",
            "Bankgiro 991-2346",
            "Bankgiro 5555-5551",
        ],
        ["Betalkonto", "Bankgiro 991-2346", "Tas bort"],
    ];
    assert_eq!(table(&html, &format!("forslag-{andring}-rubrik")), rader);
    assert!(plain(&card.replace("</", " </")).contains("Uppgift I dag Förslag"));
    let (html, besked) = setup.besluta("godkann", andring).await;
    assert_eq!(
        besked,
        "Förslaget från Claude Code (maya) är godkänt. Leverantör 1 Kontorsgrossisten AB är \
         ändrad. Ångra"
    );
    assert_eq!(table(&html, &format!("beslutat-{andring}-rubrik")), rader);
    assert!(
        plain(&beslutat(&html, andring).replace("</", " </")).contains("Uppgift Före Förslag"),
        "ett beslutat förslag visar värdet före"
    );
    assert_ne!(setup.leverantorer().await, original);
    setup.besluta("angra", andring).await;
    assert_eq!(setup.leverantorer().await, original);

    // Ett beslut kräver ett förslag och en handling som finns.
    let before = setup.allt().await;
    for fields in [
        [("handling", "godkann"), ("forslag", "999")],
        [("handling", "godkann"), ("forslag", "abc")],
        [("handling", "ta_bort"), ("forslag", "1")],
    ] {
        let response = setup.post("", &fields).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{fields:?}");
    }

    // En annan användares företag, en annan webbplats och en Bearer-token.
    let vantar = setup
        .foresla(forslag(Some(1), [(Uppgift::Ort, "Poiuyt")], Vec::new()))
        .await
        .to_string();
    let fields = [("handling", "godkann"), ("forslag", vantar.as_str())];
    let other = session_for(&setup.server, 2).await;
    let path = setup.path(LISTA);
    let response = post_form(&setup.server, Some(&other), &path, &fields, None).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(response.text().await.unwrap().contains("Sidan finns inte"));
    let response = post_form(
        &setup.server,
        Some(&setup.token),
        &path,
        &fields,
        Some("https://annan.example"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let access = common::oauth_grant_for(&setup.server, 1, "read propose")
        .await
        .access;
    let response = client_with(None)
        .post(setup.server.url(&path))
        .bearer_auth(&access)
        .header(header::ORIGIN, setup.server.url(""))
        .header(header::ACCEPT, "text/html")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(format!("handling=godkann&forslag={vantar}"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(location(&response).starts_with("/logga-in"));
    let after = setup.allt().await;
    assert_eq!(after.len(), before.len() + 2, "förslaget och dess rad");
    assert!(
        after.iter().any(|row| row.contains("status=vantar")),
        "{after:#?}"
    );

    // Loggen har en rad per beslut, utan innehåll (krav H8).
    let mut lines = Vec::new();
    for (typ, antal) in [
        ("forslag_godkant", 2),
        ("forslag_angrat", 2),
        ("forslag_avvisat", 1),
    ] {
        let marker = format!("typ=\"{typ}\"");
        setup.server.wait_for_log(&marker);
        let log = setup.server.log();
        let found: Vec<_> = log.lines().filter(|line| line.contains(&marker)).collect();
        assert_eq!(found.len(), antal, "{typ}: {found:#?}");
        for line in found {
            for part in [
                "user_id=1".to_owned(),
                format!("organisation_id={}", setup.id),
                "forslag_id=".to_owned(),
                format!("grant_id={GRANT_ID}"),
            ] {
                assert!(line.contains(&part), "{part}: {line}");
            }
            lines.push(line.to_owned());
        }
    }
    let log = setup.server.log();
    assert!(log.contains("TRACE"), "ingen rad på nivån trace");
    for secret in [
        "Qwertzu",
        "640823",
        "Zyxwvut",
        "Asdfghj",
        "5555-5551",
        "55555551",
        "Poiuyt",
    ] {
        let lines: Vec<_> = log.lines().filter(|line| line.contains(secret)).collect();
        assert!(lines.is_empty(), "{secret}: {lines:#?}");
    }
    println!("{}", lines.join("\n"));
}

/// Krav G14, G15, W103 och W104: varje orsak till att ett förslag inte går att godkänna eller ångra,
/// och de tio senaste beslutade.
#[tokio::test]
async fn forslag_forms_orsaker() {
    let setup = Setup::new().await;
    let (core, user, id) = setup.core().await;
    // Leverantörerna A1, A2 och så vidare, med två betalkonton var. Det första är förvalt.
    let uppgifter = |namn: &str| Uppgifter {
        namn: namn.to_owned(),
        land: "SE".to_owned(),
        betalningsvillkor: "30".to_owned(),
        ..Uppgifter::default()
    };
    let mut konton = vec![(0, 0)];
    for nummer in 1..=10 {
        core.register(
            user,
            &id,
            &uppgifter(&format!("A{nummer}")),
            &konto(Sort::Bankgiro, "991-2346"),
        )
        .await
        .unwrap();
        core.add_betalkonto(
            user,
            &id,
            nummer,
            &konto(Sort::Bankgiro, "5555-5551"),
            false,
        )
        .await
        .unwrap();
        let sparade = core.leverantor(user, &id, nummer).await.unwrap();
        let sparade = sparade.leverantor.betalkonton;
        konton.push((sparade[0].id, sparade[1].id));
    }
    let andra = async |nummer: i64, ny: Uppgifter| {
        let handelse = core.leverantor(user, &id, nummer).await.unwrap().historik[0].id;
        core.change(user, &id, nummer, handelse, &ny).await.unwrap();
    };
    let anna = Uppgifter {
        organisationsnummer: "811218-9876".to_owned(),
        momsregistreringsnummer: "SE811218987601".to_owned(),
        ..uppgifter("Anna Snickare")
    };
    andra(1, anna).await;
    let villkor = [(Uppgift::Betalningsvillkor, "60")];

    // Förslagen sparas, sedan ändras leverantörerna, och orsaken jämförs ordagrant.
    let mut vantade = Vec::new();
    let mut foresla = async |nytt, orsak: &str| {
        let id = setup.foresla(nytt).await;
        vantade.push((id, orsak.to_owned()));
    };
    let ny = |orgnr| {
        forslag(
            None,
            [
                (Uppgift::Namn, "Ny AB"),
                (Uppgift::Land, "SE"),
                (Uppgift::Organisationsnummer, orgnr),
            ],
            Vec::new(),
        )
    };
    foresla(
        ny("811218-9876"),
        "Anna Snickare har redan organisationsnumret",
    )
    .await;
    foresla(
        forslag(
            Some(1),
            [(Uppgift::Momsregistreringsnummer, "SE811218987601")],
            Vec::new(),
        ),
        "Anna Snickare har redan momsregistreringsnumret",
    )
    .await;
    foresla(
        forslag(Some(2), villkor, Vec::new()),
        "betalningsvillkoret har ändrats sedan förslaget skapades",
    )
    .await;
    foresla(
        forslag(Some(3), [], vec![NyKontoandring::TaBort(konton[3].1)]),
        "betalkontot bankgiro 5555-5551 finns inte längre",
    )
    .await;
    foresla(
        forslag(
            Some(4),
            [],
            vec![lagg_till(Sort::Plusgiro, "28 65 43-4", false)],
        ),
        "leverantören har redan betalkontot plusgiro 28 65 43-4",
    )
    .await;
    foresla(
        forslag(
            Some(5),
            villkor,
            vec![lagg_till(Sort::Plusgiro, "28 65 43-4", true)],
        ),
        "betalningsvillkoret har ändrats sedan förslaget skapades och det förvalda betalkontot \
         har ändrats sedan förslaget skapades",
    )
    .await;
    foresla(
        forslag(Some(6), [], vec![NyKontoandring::TaBort(konton[6].1)]),
        "betalkontot bankgiro 5555-5551 är förvalt, och leverantören har fler betalkonton",
    )
    .await;
    let html = setup.page(LISTA).await;
    for (forslag, _) in &vantade[2..] {
        let godkann = format!("forslag-{forslag}-godkann");
        assert_eq!(knapp(&html, &godkann), (false, None), "{forslag}");
    }

    let fyrtiofem = |namn| Uppgifter {
        betalningsvillkor: "45".to_owned(),
        ..uppgifter(namn)
    };
    andra(2, fyrtiofem("A2")).await;
    core.remove_betalkonto(user, &id, 3, konton[3].1)
        .await
        .unwrap();
    core.add_betalkonto(user, &id, 4, &konto(Sort::Plusgiro, "28 65 43-4"), false)
        .await
        .unwrap();
    andra(5, fyrtiofem("A5")).await;
    core.set_forvalt(user, &id, 5, konton[5].1).await.unwrap();
    core.set_forvalt(user, &id, 6, konton[6].1).await.unwrap();

    let html = setup.page(LISTA).await;
    let before = setup.allt().await;
    for (forslag, orsak) in &vantade {
        let text = format!(
            "Förslaget går inte att godkänna: {orsak}. Avvisa det och be programmet föreslå på nytt."
        );
        let godkann = format!("forslag-{forslag}-godkann");
        assert_eq!(knapp(&html, &godkann), (true, Some(text.clone())));
        // "Godkänn" är inaktiv, men servern prövar också ett eget POST.
        let (_, besked) = setup.besluta("godkann", *forslag).await;
        assert_eq!(
            besked,
            "Förslaget gick inte att godkänna, eftersom leverantörsregistret har ändrats. \
             Orsaken står i förslaget."
        );
        println!("{text}");
    }
    assert_eq!(setup.allt().await, before);
    // Kolumnen "I dag" har värdet nu, också för det förvalda betalkontot.
    assert_eq!(
        table(&html, &format!("forslag-{}-rubrik", vantade[5].0)),
        [
            ["Betalningsvillkor", "45 dagar", "60 dagar"],
            ["Nytt betalkonto", "–", "Plusgiro 28 65 43-4"],
            [
                "Förvalt betalkonto",
                "Bankgiro 5555-5551",
                "Plusgiro 28 65 43-4"
            ],
        ]
    );
    for (forslag, _) in &vantade {
        let (_, besked) = setup.besluta("avvisa", *forslag).await;
        assert!(
            besked.ends_with("är avvisat. Inget har ändrats."),
            "{besked}"
        );
    }

    // Godkända förslag som inte går att ångra.
    let med_orgnr = Uppgifter {
        organisationsnummer: "556677-8899".to_owned(),
        ..uppgifter("A9")
    };
    andra(9, med_orgnr.clone()).await;
    let mut godkanda = Vec::new();
    for (nummer, orsak) in [
        (7, "leverantören har ändrats efter godkännandet."),
        (8, "ett annat förslag om leverantören väntar."),
        (9, "Kontorsgrossisten AB har fått organisationsnumret."),
        (10, "leverantören är borttagen."),
    ] {
        let uppgift = if nummer == 9 {
            (Uppgift::Organisationsnummer, "")
        } else {
            villkor[0]
        };
        let forslag = setup
            .foresla(forslag(Some(nummer), [uppgift], Vec::new()))
            .await;
        let (_, besked) = setup.besluta("godkann", forslag).await;
        assert!(besked.ends_with("är ändrad. Ångra"), "{besked}");
        godkanda.push((forslag, orsak));
    }
    core.set_aktiv(user, &id, 7, false).await.unwrap();
    setup
        .foresla(forslag(Some(8), [(Uppgift::Ort, "Umeå")], Vec::new()))
        .await;
    core.register(
        user,
        &id,
        &Uppgifter {
            namn: "Kontorsgrossisten AB".to_owned(),
            ..med_orgnr
        },
        &BetalkontoInput::default(),
    )
    .await
    .unwrap();
    core.remove(user, &id, 10).await.unwrap();

    let html = setup.page(LISTA).await;
    let before = setup.allt().await;
    for (forslag, orsak) in &godkanda {
        let text = format!("Går inte att ångra, eftersom {orsak}");
        let angra = format!("beslutat-{forslag}-angra");
        assert_eq!(knapp(&html, &angra), (true, Some(text.clone())));
        let (_, besked) = setup.besluta("angra", *forslag).await;
        assert_eq!(
            besked,
            "Förslaget gick inte att ångra, eftersom leverantörsregistret har ändrats. Orsaken \
             står under Beslutade förslag."
        );
        println!("{text}");
    }
    assert_eq!(setup.allt().await, before);
    let li = plain(beslutat(&html, godkanda[3].0));
    assert!(li.contains("Uppgifterna är raderade."), "{li}");

    // Elva är beslutade, och de tio senaste visas, det senaste först.
    let alla: Vec<i64> = vantade
        .iter()
        .map(|(id, _)| *id)
        .chain(godkanda.iter().map(|(id, _)| *id))
        .rev()
        .collect();
    assert_eq!(alla.len(), 11);
    let visade: Vec<i64> = html
        .match_indices(" id=\"beslutat-")
        .filter_map(|(at, marker)| {
            let id = html[at + marker.len()..].split('"').next()?;
            id.parse().ok()
        })
        .collect();
    assert_eq!(visade, alla[..10]);
}

/// Krav V17, W86, W87 och W92: ett förslag som väntar syns på de andra sidorna, och leverantören
/// går inte att ta bort.
#[tokio::test]
async fn waiting_forslag_is_shown() {
    let setup = Setup::new().await;
    let card = async || {
        let html = setup.page("").await;
        let at = html
            .find("aria-labelledby=\"leverantorer-heading\"")
            .unwrap();
        let card = &html[at..at + html[at..].find("</section>").unwrap()];
        let link = format!("href=\"{}\"", setup.path("/leverantorer#forslag"));
        (
            plain(&card[card.find('>').unwrap() + 1..].replace("</", " </")),
            card.contains(&link),
        )
    };
    let (text, link) = card().await;
    assert!(!text.contains("förslag") && !link, "{text}");

    // Utan leverantörer.
    setup
        .foresla(forslag(
            None,
            [(Uppgift::Namn, "Ny AB"), (Uppgift::Land, "SE")],
            Vec::new(),
        ))
        .await;
    let (text, link) = card().await;
    assert_eq!(
        text,
        "Leverantörer Företaget har inga leverantörer i Maya än. Registrera leverantör 1 förslag \
         väntar på ditt godkännande."
    );
    assert!(link);
    let html = setup.page(LISTA).await;
    let text = main_text(&html);
    let (forslaget, tomt) = (
        text.find("1 förslag väntar på ditt godkännande").unwrap(),
        text.find("Företaget har inga leverantörer i Maya än.")
            .unwrap(),
    );
    assert!(forslaget < tomt, "förslagen står först");

    setup.grossisten().await;
    setup
        .register(&[("namn", "Åkes Bygg AB"), ("land", "SE")])
        .await;
    let id = setup
        .foresla(forslag(
            Some(1),
            [(Uppgift::Betalningsvillkor, "60")],
            Vec::new(),
        ))
        .await;
    let (text, link) = card().await;
    assert_eq!(
        text,
        "Leverantörer 2 leverantörer Visa leverantörer 2 förslag väntar på ditt godkännande."
    );
    assert!(link);
    let html = setup.page(LISTA).await;
    let lista = table(&html, "Leverantörer");
    assert_eq!(
        lista[0][0],
        "Kontorsgrossisten AB Leverantör 1I ett förslag som väntar"
    );
    assert_eq!(lista[1][0], "Åkes Bygg AB Leverantör 2");

    const I_STALLET: &str = "Leverantören kan tas bort när förslaget är godkänt eller avvisat.";
    let ta_bort = format!("href=\"{}\"", setup.path("/leverantorer/1/ta-bort"));
    let html = setup.page("/leverantorer/1").await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Ett förslag från Claude Code (maya) vill ändra leverantören. Visa förslaget")
    );
    let link = format!(
        "href=\"{}\"",
        setup.path(&format!("/leverantorer#forslag-{id}"))
    );
    assert!(html.contains(&link), "{link}");
    assert!(
        html.find("vill ändra leverantören.").unwrap() < html.find("m-form-groups").unwrap(),
        "rutan står över korten"
    );
    assert!(main_text(&html).contains(I_STALLET));
    assert!(!html.contains(&ta_bort), "knappen finns kvar");
    // Leverantören utan förslag är som förut.
    let html = setup.page("/leverantorer/2").await;
    assert_eq!(notice(&html), None);
    assert!(!main_text(&html).contains(I_STALLET));

    // Ett eget POST, till exempel från en flik som öppnades före förslaget, tar inte bort den.
    let before = setup.allt().await;
    let (to, html) = setup.follow("/1/ta-bort", &[]).await;
    assert_eq!(to, setup.path("/leverantorer/1"));
    assert_eq!(
        notice(&html).as_deref(),
        Some("Leverantören är inte borttagen, eftersom ett förslag om den väntar.")
    );
    assert_eq!(setup.allt().await, before);

    // Efter beslutet går det.
    setup.besluta("avvisa", id).await;
    let html = setup.page("/leverantorer/1").await;
    assert_eq!(notice(&html), None);
    assert!(html.contains(&ta_bort), "{html}");
    let (_, html) = setup.follow("/1/ta-bort", &[]).await;
    assert_eq!(
        notice(&html).as_deref(),
        Some("Kontorsgrossisten AB är borttagen.")
    );
    let li = plain(&beslutat(&html, id).replace("</", " </"));
    assert!(li.contains("Uppgifterna är raderade."), "{li}");
}

/// Punkt 11 i acceptanstestet: historiken går inte att ändra eller rensa med SQL direkt mot filen,
/// och en annan användare får 404 för leverantören (krav D32 och S35).
#[tokio::test]
async fn acceptance_11() {
    let setup = Setup::new().await;
    setup.grossisten().await;
    let file = setup
        .server
        .data_dir
        .path()
        .join(format!("org/{}.db", setup.id));
    let before = all_rows(&file, &["leverantorhandelse", "leverantorhandelse_falt"]).await;
    assert!(before.len() > 1, "{before:?}");

    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", file.display()))
        .await
        .unwrap();
    for statement in [
        "DELETE FROM leverantorhandelse",
        "UPDATE leverantorhandelse SET user_name = 'X'",
    ] {
        let error = sqlx::query(statement).execute(&mut conn).await.unwrap_err();
        // SQLITE_CONSTRAINT_TRIGGER, alltså RAISE i en trigger.
        let code = error
            .as_database_error()
            .unwrap()
            .code()
            .unwrap()
            .into_owned();
        assert_eq!(code, "1811", "{statement}: {error}");
    }
    conn.close().await.unwrap();
    assert_eq!(
        all_rows(&file, &["leverantorhandelse", "leverantorhandelse_falt"]).await,
        before
    );

    let path = setup.path("/leverantorer/1");
    let other = session_for(&setup.server, 2).await;
    let response = get(&setup.server, Some(&other), &path).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let html = response.text().await.unwrap();
    assert!(html.contains("Sidan finns inte"), "{html}");
    assert!(!html.contains("Kontorsgrossisten"), "{html}");
    let response = get(&setup.server, Some(&setup.token), &path).await;
    assert_eq!(response.status(), StatusCode::OK);
}
