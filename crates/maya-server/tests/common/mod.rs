//! Startar det riktiga programmet på en ledig port med en tillfällig datakatalog.

#![allow(dead_code, reason = "varje testfil använder sin del")]

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use sqlx::{Connection, SqliteConnection};
use tempfile::TempDir;

pub struct Server {
    child: Child,
    log: Arc<Mutex<Vec<String>>>,
    pub data_dir: TempDir,
    /// Värd och port i den offentliga adressen, till exempel `localhost:41234`. Tom om
    /// adressen inte är http.
    pub address: String,
}

impl Server {
    /// Startar med en tom datakatalog och väntar tills servern svarar.
    pub fn start() -> Self {
        Self::start_in(tempfile::tempdir().unwrap(), &[])
    }

    /// Startar med en befintlig datakatalog.
    pub fn start_in(data_dir: TempDir, args: &[&str]) -> Self {
        Self::spawn(data_dir, args, &[], "nås på http")
    }

    /// Startar med flaggor och miljövariabler och väntar på en rad med `ready` i loggen.
    pub fn launch(args: &[&str], env: &[(&str, &str)], ready: &str) -> Self {
        Self::spawn(tempfile::tempdir().unwrap(), args, env, ready)
    }

    fn spawn(data_dir: TempDir, args: &[&str], env: &[(&str, &str)], ready: &str) -> Self {
        let mut command = maya(data_dir.path());
        command.args(args).envs(env.iter().copied());
        let mut child = command.spawn().unwrap();
        let log = collect_log(&mut child);
        let mut server = Self {
            child,
            log,
            data_dir,
            address: String::new(),
        };
        server.wait_for_log(ready);
        // Adressen står i startloggen, eller i länken med engångskoden när loggnivån är lägre.
        let log = server.log();
        server.address = log
            .split("http://")
            .nth(1)
            .and_then(|rest| rest.split(['/', ' ']).next())
            .unwrap_or_default()
            .to_owned();
        server
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    pub fn port(&self) -> u16 {
        self.address.rsplit(':').next().unwrap().parse().unwrap()
    }

    /// Allt som har loggats hittills.
    pub fn log(&self) -> String {
        self.log.lock().unwrap().join("\n")
    }

    /// Stoppar servern och lämnar över datakatalogen.
    pub fn into_data_dir(mut self) -> TempDir {
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::mem::replace(&mut self.data_dir, tempfile::tempdir().unwrap())
    }

    /// Väntar på en rad i loggen som innehåller `text`.
    pub fn wait_for_log(&mut self, text: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let log = self.log.lock().unwrap().clone();
            if let Some(line) = log.iter().find(|line| line.contains(text)) {
                return line.clone();
            }
            if Instant::now() > deadline || self.child.try_wait().unwrap().is_some() {
                panic!("\"{text}\" finns inte i loggen:\n{}", log.join("\n"));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn signal(&self, name: &str) {
        let status = Command::new("kill")
            .args(["-s", name, &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// Väntar tills programmet har avslutats och svarar med felkod och hur lång tid det tog.
    pub fn wait_for_exit(&mut self, limit: Duration) -> (ExitStatus, Duration) {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return (status, start.elapsed());
            }
            assert!(start.elapsed() < limit, "maya avslutades inte i tid");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Kör SQL i serverns databas från en egen connection.
    pub async fn sql(&self, statement: &'static str) {
        sql(self.data_dir.path(), statement).await;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Programmet med en ledig port och utan inställningar från omgivningen.
pub fn maya(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_maya"));
    command
        // En ledig port. Som miljövariabel, så att ett test kan ange --listen.
        .env("MAYA_LISTEN", "127.0.0.1:0")
        .env_remove("MAYA_DATA_DIR")
        .env_remove("MAYA_LOG_LEVEL")
        .env_remove("MAYA_PUBLIC_URL")
        .arg("--data-dir")
        .arg(data_dir)
        .stderr(Stdio::piped());
    command
}

pub async fn sql(data_dir: &Path, statement: &'static str) {
    let url = format!("sqlite://{}", data_dir.join("maya.db").display());
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    sqlx::query(statement).execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
}

/// En användare med en passkey och en session, direkt i databasen. Svarar med cookiens värde.
/// Sessionen upphör vid `expires_at`, i UTC som `2999-01-01T00:00:00Z`.
pub async fn create_session(data_dir: &Path, expires_at: &str) -> String {
    use sha2::{Digest, Sha256};

    let url = format!("sqlite://{}", data_dir.join("maya.db").display());
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    sqlx::query(
        "INSERT OR IGNORE INTO user_account (id, user_handle, email, name, created_at)
         VALUES (1, '7d5a2c8e-0f6b-4b1e-9d3a-2f1c0e9b8a77', 'anna@example.se', 'Anna Andersson',
                 '2026-12-20T12:00:00Z')",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::query(
        "INSERT OR IGNORE INTO passkey (id, user_id, credential_id, data, name, created_at)
         VALUES (1, 1, x'01', '{}', 'Firefox på Linux', '2026-12-20T12:00:00Z')",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    let token = format!("test-{expires_at}");
    sqlx::query(
        "INSERT INTO session (token_hash, user_id, passkey_id, created_at, expires_at)
         VALUES (?, 1, 1, '2026-12-20T12:00:00Z', ?)",
    )
    .bind(Sha256::digest(token.as_bytes()).to_vec())
    .bind(expires_at)
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    token
}

/// En annan användare med id `user`, en passkey och en giltig session. Svarar med cookiens värde.
pub async fn session_for(server: &Server, user: i64) -> String {
    use sha2::{Digest, Sha256};

    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    sqlx::query(
        "INSERT INTO user_account (id, user_handle, email, name, created_at)
         VALUES (?, ?, ?, ?, '2026-12-20T12:00:00Z')",
    )
    .bind(user)
    .bind(format!("00000000-0000-4000-8000-{user:012}"))
    .bind(format!("user{user}@example.se"))
    .bind(format!("Användare {user}"))
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO passkey (id, user_id, credential_id, data, name, created_at)
         VALUES (?, ?, ?, '{}', 'Chromium på Linux', '2026-12-20T12:00:00Z')",
    )
    .bind(user)
    .bind(user)
    .bind(user.to_be_bytes().to_vec())
    .execute(&mut conn)
    .await
    .unwrap();
    let token = format!("test-user-{user}");
    sqlx::query(
        "INSERT INTO session (token_hash, user_id, passkey_id, created_at, expires_at)
         VALUES (?, ?, ?, '2026-12-20T12:00:00Z', '2999-01-01T00:00:00Z')",
    )
    .bind(Sha256::digest(token.as_bytes()).to_vec())
    .bind(user)
    .bind(user)
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    token
}

/// En giltig session.
pub async fn session(server: &Server) -> String {
    create_session(server.data_dir.path(), "2999-01-01T00:00:00Z").await
}

/// En klient som inte följer omdirigeringar och skickar `token` som `maya_session`.
pub fn client_with(token: Option<&str>) -> reqwest::Client {
    let mut headers = reqwest::header::HeaderMap::new();
    if let Some(token) = token {
        headers.insert(
            reqwest::header::COOKIE,
            format!("maya_session={token}").parse().unwrap(),
        );
    }
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .default_headers(headers)
        .build()
        .unwrap()
}

/// Engångskoden som servern skrev vid första start. Den skrivs efter raden som
/// `Server::start` väntar på, så den kan behöva några millisekunder till.
pub fn first_code(server: &Server) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let log = server.log();
        if let Some(code) = log
            .lines()
            .find_map(|line| line.split("/skapa-konto#").nth(1))
        {
            return code.trim().to_owned();
        }
        assert!(
            Instant::now() < deadline,
            "ingen engångskod i loggen:\n{log}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// En webbläsare i mjukvara: anropar server functions med JSON, som sidorna gör, och
/// håller reda på cookien.
pub struct Browser {
    client: reqwest::Client,
    base: String,
    origin: String,
    pub cookie: Option<String>,
    /// `Set-Cookie` i det senaste svaret.
    pub set_cookie: Option<String>,
}

/// Ett fel från en server function: statuskoden och problemets kod.
#[derive(Debug, PartialEq, Eq)]
pub struct CallError {
    pub status: u16,
    pub problem: String,
}

pub const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:146.0) Gecko/20100101 Firefox/146.0";

impl Browser {
    pub fn new(server: &Server) -> Self {
        Self::at(&server.url(""), &server.url(""))
    }

    /// `base` är adressen som anropen går till och `origin` den som webbläsaren skickar.
    pub fn at(base: &str, origin: &str) -> Self {
        Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(USER_AGENT)
                .build()
                .unwrap(),
            base: base.to_owned(),
            origin: origin.to_owned(),
            cookie: None,
            set_cookie: None,
        }
    }

    pub fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .header(reqwest::header::ORIGIN, &self.origin);
        if let Some(cookie) = &self.cookie {
            request = request.header(reqwest::header::COOKIE, format!("maya_session={cookie}"));
        }
        request
    }

    /// Läser `Set-Cookie` i ett svar, som webbläsaren gör.
    pub fn remember(&mut self, response: &reqwest::Response) {
        self.set_cookie = response
            .headers()
            .get(reqwest::header::SET_COOKIE)
            .map(|value| value.to_str().unwrap().to_owned());
        if let Some(set_cookie) = &self.set_cookie {
            let value = set_cookie
                .split(';')
                .next()
                .unwrap()
                .trim_start_matches("maya_session=");
            self.cookie =
                (!value.is_empty() && !set_cookie.contains("Max-Age=0")).then(|| value.to_owned());
        }
    }

    /// Anropar en server function med JSON och svarar med JSON eller felet.
    pub async fn call(
        &mut self,
        path: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, CallError> {
        let response = self
            .request(reqwest::Method::POST, path)
            .json(&body)
            .send()
            .await
            .unwrap();
        self.remember(&response);
        let status = response.status();
        let text = response.text().await.unwrap();
        if status.is_success() {
            Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::Null))
        } else {
            let problem = text.split('|').nth(1).unwrap_or(&text).to_owned();
            Err(CallError {
                status: status.as_u16(),
                problem,
            })
        }
    }

    /// Registrerar en passkey på `device` med en påbörjad registrering.
    pub async fn register(
        &mut self,
        device: &mut maya_core::auth::soft_authenticator::SoftAuthenticator,
        started: Result<serde_json::Value, CallError>,
    ) -> Result<serde_json::Value, CallError> {
        let started = started?;
        let credential = device.register(started["challenge"].clone()).await;
        self.call(
            "/api/auth/finish_registration",
            serde_json::json!({ "ceremony": started["ceremony"], "credential": credential }),
        )
        .await
    }

    /// Skapar ett konto med `code` och en passkey på `device`.
    pub async fn create_account(
        &mut self,
        device: &mut maya_core::auth::soft_authenticator::SoftAuthenticator,
        code: &str,
        name: &str,
        email: &str,
    ) -> Result<serde_json::Value, CallError> {
        let started = self
            .call(
                "/api/auth/start_new_account",
                serde_json::json!({ "code": code, "name": name, "email": email }),
            )
            .await;
        self.register(device, started).await
    }

    /// Loggar in med `device` och svarar med sökvägen att gå till.
    pub async fn login(
        &mut self,
        device: &mut maya_core::auth::soft_authenticator::SoftAuthenticator,
        persistent: bool,
    ) -> Result<serde_json::Value, CallError> {
        let started = self
            .call("/api/auth/start_login", serde_json::json!({}))
            .await?;
        let credential = device.login(started["challenge"].clone()).await;
        self.call(
            "/api/auth/finish_login",
            serde_json::json!({
                "ceremony": started["ceremony"],
                "credential": credential,
                "persistent": persistent,
                "next": "/konto",
            }),
        )
        .await
    }

    /// Bekräftar begäran i `query` med `device` och svarar med adressen till klienten.
    pub async fn grant(
        &mut self,
        device: &mut maya_core::auth::soft_authenticator::SoftAuthenticator,
        query: &str,
    ) -> Result<String, CallError> {
        let started = self
            .call("/api/oauth/start", serde_json::json!({ "query": query }))
            .await?;
        let credential = device.login(started["challenge"].clone()).await;
        let location = self
            .call(
                "/api/oauth/finish",
                serde_json::json!({ "ceremony": started["ceremony"], "credential": credential }),
            )
            .await?;
        Ok(location.as_str().unwrap().to_owned())
    }
}

/// `maya registration-code` mot serverns datakatalog. Svarar med koden.
pub fn registration_code(server: &Server) -> String {
    let mut command = maya(server.data_dir.path());
    command.args(["registration-code", "--public-url", &server.url("")]);
    let output = command.stdout(Stdio::piped()).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .split("/skapa-konto#")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned()
}

/// Ett nytt konto med en passkey, och en webbläsare som är inloggad med det. Det första
/// kontot använder koden från starten.
pub async fn account(
    server: &Server,
    name: &str,
    email: &str,
) -> (
    Browser,
    maya_core::auth::soft_authenticator::SoftAuthenticator,
) {
    let code = if server.log().contains("/skapa-konto#") && count_sync(server, "user_account") == 0
    {
        first_code(server)
    } else {
        registration_code(server)
    };
    let mut browser = Browser::new(server);
    let mut device = device(server);
    browser
        .create_account(&mut device, &code, name, email)
        .await
        .unwrap();
    assert!(browser.cookie.is_some(), "kontot loggade inte in");
    (browser, device)
}

fn count_sync(server: &Server, table: &'static str) -> i64 {
    let path = server.data_dir.path().to_owned();
    std::thread::spawn(move || {
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(count(&path, table))
    })
    .join()
    .unwrap()
}

/// En enhet med egna passkeys för serverns offentliga adress.
pub fn device(server: &Server) -> maya_core::auth::soft_authenticator::SoftAuthenticator {
    maya_core::auth::soft_authenticator::SoftAuthenticator::new(server.url("").parse().unwrap())
}

/// Kör en query med en kolumn av BLOB i serverns databas.
pub async fn count(data_dir: &Path, table: &'static str) -> i64 {
    let url = format!("sqlite://{}", data_dir.join("maya.db").display());
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    let query = format!("SELECT count(*) FROM {table}");
    let count = sqlx::query_scalar(sqlx::AssertSqlSafe(query))
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    count
}

pub async fn query_blobs(data_dir: &Path, query: &'static str) -> Vec<Vec<u8>> {
    let url = format!("sqlite://{}", data_dir.join("maya.db").display());
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    let rows = sqlx::query_scalar(query)
        .fetch_all(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    rows
}

fn collect_log(child: &mut Child) -> Arc<Mutex<Vec<String>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let stderr = BufReader::new(child.stderr.take().unwrap());
    let sink = log.clone();
    thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            sink.lock().unwrap().push(line);
        }
    });
    log
}

/// Tokens som `oauth_token_for` lade in.
pub struct OAuthTokens {
    pub access: String,
    pub refresh: String,
    pub client_id: String,
    pub grant_id: i64,
}

/// En klient, ett godkännande för `user` med scope `scope` och resursen på `server`, och ett par
/// tokens, direkt i databasen. Användaren måste finnas, till exempel från `session_for`.
pub async fn oauth_grant_for(server: &Server, user: i64, scope: &str) -> OAuthTokens {
    oauth_grant_with(server, user, scope, &server.url("/mcp")).await
}

/// Som `oauth_grant_for`, med godkännandet för `resource`.
pub async fn oauth_grant_with(
    server: &Server,
    user: i64,
    scope: &str,
    resource: &str,
) -> OAuthTokens {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let client_id = format!("testklient{n:011}");
    let url = format!(
        "sqlite://{}",
        server.data_dir.path().join("maya.db").display()
    );
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    sqlx::query(
        "INSERT INTO oauth_client (id, name, redirect_uris, created_at)
         VALUES (?, 'Claude Code', '[\"http://localhost:5555/callback\"]', '2026-12-22T10:00:00Z')",
    )
    .bind(&client_id)
    .execute(&mut conn)
    .await
    .unwrap();
    let passkey: i64 = sqlx::query_scalar("SELECT id FROM passkey WHERE user_id = ? LIMIT 1")
        .bind(user)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    let grant_id: i64 = sqlx::query_scalar(
        "INSERT INTO oauth_grant (user_id, client_id, scope, resource, passkey_id, created_at)
         VALUES (?, ?, ?, ?, ?, '2026-12-22T10:00:00Z') RETURNING id",
    )
    .bind(user)
    .bind(&client_id)
    .bind(scope)
    .bind(resource)
    .bind(passkey)
    .fetch_one(&mut conn)
    .await
    .unwrap();
    let access = format!("test-access-{n}");
    let refresh = format!("test-refresh-{n}");
    for (token, kind) in [(&access, "access"), (&refresh, "refresh")] {
        sqlx::query(
            "INSERT INTO oauth_token (token_hash, grant_id, kind, created_at, expires_at)
             VALUES (?, ?, ?, '2026-12-22T10:00:00Z', '2999-01-01T00:00:00Z')",
        )
        .bind(Sha256::digest(token.as_bytes()).to_vec())
        .bind(grant_id)
        .bind(kind)
        .execute(&mut conn)
        .await
        .unwrap();
    }
    conn.close().await.unwrap();
    OAuthTokens {
        access,
        refresh,
        client_id,
        grant_id,
    }
}

/// En användare med id 1 som `session` skapar, och en access token för henne.
pub async fn oauth_token(server: &Server) -> String {
    session(server).await;
    oauth_grant_for(server, 1, "read").await.access
}

/// Ett företag i en datakatalog som i steg 4.
pub struct Step4 {
    pub data_dir: TempDir,
    pub id: String,
    /// Cookien för användaren med id 1, som registrerade företaget.
    pub token: String,
}

/// En datakatalog som i steg 4: ett konto med en session och Exempelbolaget AB, 556677-8899,
/// vars fil bara har migrationen 0001 (krav Q4).
pub async fn step_4_data_dir() -> Step4 {
    let server = Server::start();
    let token = session(&server).await;
    let response = client_with(Some(&token))
        .post(server.url("/foretag/nytt"))
        .header(reqwest::header::ORIGIN, server.url(""))
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body("organisationsnummer=556677-8899&namn=Exempelbolaget+AB")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    let id = response.headers()[reqwest::header::LOCATION]
        .to_str()
        .unwrap()
        .trim_start_matches("/foretag/")
        .to_owned();
    let data_dir = server.into_data_dir();

    // Filen görs om med bara 0001, som programmet i steg 4 gjorde den.
    let path = data_dir.path().join("org").join(format!("{id}.db"));
    let conn = older_file(&path, &id, &["0001_organisation.sql"]).await;
    conn.close().await.unwrap();
    Step4 {
        data_dir,
        id,
        token,
    }
}

/// Gör om företagets fil med bara migrationerna `names` ur `org_migrations` och raden i
/// `organisation`, som ett äldre program gjorde den. Svarar med en öppen connection.
async fn older_file(path: &Path, id: &str, names: &[&str]) -> SqliteConnection {
    std::fs::remove_file(path).unwrap();
    let migrations = tempfile::tempdir().unwrap();
    for name in names {
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../maya-core/org_migrations")
                .join(name),
            migrations.path().join(name),
        )
        .unwrap();
    }
    let migrator = sqlx::migrate::Migrator::new(migrations.path())
        .await
        .unwrap();
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}?mode=rwc", path.display()))
        .await
        .unwrap();
    sqlx::raw_sql("PRAGMA journal_mode = WAL")
        .execute(&mut conn)
        .await
        .unwrap();
    migrator.run_direct(None, &mut conn, false).await.unwrap();
    sqlx::query("INSERT INTO organisation (id, organisationsnummer, name) VALUES (?, ?, ?)")
        .bind(id)
        .bind("5566778899")
        .bind("Exempelbolaget AB")
        .execute(&mut conn)
        .await
        .unwrap();
    conn
}

/// Företagsformen, räkenskapsåret och händelserna för dem i en fil från steg 5.
const STEP_5_ROWS: &str = "
    INSERT INTO foretagsform (id, form, svar, kalenderar) VALUES (1, 'aktiebolag', NULL, 0);
    INSERT INTO handelse (kind, form, svar, at, user_id, user_name)
    VALUES ('foretagsform', 'aktiebolag', NULL, '2026-12-22T12:00:00Z', 1, 'Anna Andersson');
    INSERT INTO rakenskapsar (start, slut, forsta) VALUES ('2026-01-01', '2026-12-31', 1);
    INSERT INTO handelse (kind, start, slut, forsta, at, user_id, user_name)
    VALUES ('skapat', '2026-01-01', '2026-12-31', 1, '2026-12-22T12:01:00Z', 1,
            'Anna Andersson');";

/// En datakatalog som i steg 5: ett konto med en session och Exempelbolaget AB, 556677-8899,
/// vars fil har migrationerna 0001 och 0002, företagsformen aktiebolag, räkenskapsåret
/// 2026-01-01 – 2026-12-31 och händelserna för dem (krav Q5 i spec 006).
pub async fn step_5_data_dir() -> Step4 {
    let step4 = step_4_data_dir().await;
    let path = step4
        .data_dir
        .path()
        .join("org")
        .join(format!("{}.db", step4.id));
    let mut conn = older_file(
        &path,
        &step4.id,
        &["0001_organisation.sql", "0002_rakenskapsar.sql"],
    )
    .await;
    sqlx::raw_sql(STEP_5_ROWS).execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
    step4
}

/// En datakatalog som i steg 6: ett konto med en session och Exempelbolaget AB, 556677-8899,
/// vars fil har migrationerna 0001 till 0003 och rader i alla tabeller från steg 3 till 6:
/// räkenskapsåret från `step_5_data_dir`, en kontoplan och ett förslag som väntar (krav Q4 i
/// spec 007).
pub async fn step_6_data_dir() -> Step4 {
    let step4 = step_4_data_dir().await;
    let path = step4
        .data_dir
        .path()
        .join("org")
        .join(format!("{}.db", step4.id));
    let mut conn = older_file(
        &path,
        &step4.id,
        &[
            "0001_organisation.sql",
            "0002_rakenskapsar.sql",
            "0003_kontoplan.sql",
        ],
    )
    .await;
    sqlx::raw_sql(STEP_5_ROWS).execute(&mut conn).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO kontoplan (id, kalla, urval_version, antal_konton, at, user_id, user_name)
         VALUES (1, 'Mayas kontoplan för aktiebolag, version 1, BAS 2026 v 1.1', 1, 2,
                 '2026-12-23T12:00:00Z', 1, 'Anna Andersson');
         INSERT INTO kontogrupp (nummer, namn)
         VALUES (19, 'Kassa och bank'), (69, 'Övriga externa kostnader');
         INSERT INTO konto (nummer, namn, aktiv, kontogrupp, fran_urvalet)
         VALUES (1930, 'Företagskonto', 1, 19, 1), (1940, 'Övriga bankkonton', 0, 19, 1);
         INSERT INTO kontohandelse (typ, at, user_id, user_name)
         VALUES ('kontoplan_skapad', '2026-12-23T12:00:00Z', 1, 'Anna Andersson');
         INSERT INTO kontohandelse (typ, nummer, at, user_id, user_name)
         VALUES ('inaktiverat', 1940, '2026-12-23T12:01:00Z', 1, 'Anna Andersson');
         INSERT INTO forslag (id, motivering, status, at, user_id, user_name, grant_id, client_id,
                              client_name)
         VALUES (1, 'Kontot saknas.', 'vantar', '2026-12-23T13:00:00Z', 1, 'Anna Andersson', 1,
                 'testklient', 'Claude Code (maya)');
         INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer, namn)
         VALUES (1, 1, 'lagg_till', 6995, 'Molntjänster');
         INSERT INTO kontohandelse (typ, forslag_id, at, user_id, user_name)
         VALUES ('forslag_skapat', 1, '2026-12-23T13:00:00Z', 1, 'Anna Andersson');",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    step4
}

/// Schemaversionen i en SQLite-fil.
pub async fn schema_version(path: &Path) -> i64 {
    let mut conn = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let version = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    version
}

/// Filerna i `dir`, sorterade efter namn. Tom om katalogen saknas.
pub fn file_names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}
