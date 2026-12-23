//! Hjälpkod och tester som går igenom flera delar av inloggningen.

use jiff::SignedDuration;
use serde_json::Value;
use sqlx::Row;
use tempfile::TempDir;
use webauthn_rs::prelude::Url;

use super::soft_authenticator::SoftAuthenticator;
use super::*;

pub const ORIGIN: &str = "http://localhost:3000";
pub const FIREFOX_LINUX: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:146.0) Gecko/20100101 Firefox/146.0";

/// En tom databas, inloggningen ovanpå den och en klocka som testet styr.
pub struct Setup {
    pub _dir: TempDir,
    pub auth: Auth,
    pub clock: Clock,
}

impl Setup {
    pub async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();
        let clock = Clock::frozen();
        let auth = Auth::new(db, &ORIGIN.parse::<Url>().unwrap(), clock.clone()).unwrap();
        Self {
            _dir: dir,
            auth,
            clock,
        }
    }

    pub fn device(&self) -> SoftAuthenticator {
        SoftAuthenticator::new(ORIGIN.parse().unwrap())
    }

    /// Skapar ett konto med en engångskod och en passkey på `device`.
    pub async fn create_account(
        &self,
        device: &mut SoftAuthenticator,
        name: &str,
        email: &str,
    ) -> Registered {
        let code = self
            .auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await
            .unwrap();
        let started = self
            .auth
            .start_new_account(&code.code.to_string(), name, email)
            .await
            .unwrap();
        self.finish(started, device).await.unwrap()
    }

    /// Lägger till en passkey på `device` från en inloggad session.
    pub async fn add_passkey(&self, user: UserId, device: &mut SoftAuthenticator) -> Registered {
        let started = self.auth.start_session_passkey(user).await.unwrap();
        self.finish(started, device).await.unwrap()
    }

    pub async fn finish(
        &self,
        started: StartedRegistration,
        device: &mut SoftAuthenticator,
    ) -> Result<Registered, AuthError> {
        let response = device
            .register(serde_json::to_value(&started.challenge).unwrap())
            .await;
        self.auth
            .finish_registration(
                &started.ceremony,
                &serde_json::from_value(response).unwrap(),
                FIREFOX_LINUX,
            )
            .await
    }

    /// Loggar in med `device` och svarar med sessionen.
    pub async fn login(
        &self,
        device: &mut SoftAuthenticator,
        persistent: bool,
    ) -> Result<(LoggedIn, NewSession), AuthError> {
        let started = self.auth.start_login().unwrap();
        let response = device
            .login(serde_json::to_value(&started.challenge).unwrap())
            .await;
        self.auth
            .finish_login(
                &started.ceremony,
                &serde_json::from_value(response).unwrap(),
                persistent,
                None,
            )
            .await
    }

    pub async fn count(&self, table: &str) -> i64 {
        sqlx::query(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(self.auth.database().read())
            .await
            .unwrap()
            .get(0)
    }

    pub async fn execute(&self, statement: &'static str) -> Result<u64, sqlx::Error> {
        let mut tx = self.auth.database().begin_write().await?;
        let result = sqlx::query(statement).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(result.rows_affected())
    }

    pub fn advance(&self, duration: SignedDuration) {
        self.clock.advance(duration);
    }
}

/// Om två tider skiljer sig med högst en sekund, eftersom tiden går medan testet körs.
pub fn close(a: jiff::Timestamp, b: jiff::Timestamp) -> bool {
    (a - b).abs() <= SignedDuration::from_secs(1)
}

pub fn minutes(n: i64) -> SignedDuration {
    SignedDuration::from_mins(n)
}

#[tokio::test]
async fn account_creation_is_atomic() {
    let setup = Setup::new().await;
    let mut device = setup.device();

    let registered = setup
        .create_account(&mut device, "Anna Andersson", "anna@example.se")
        .await;

    assert!(registered.new_account);
    assert_eq!(registered.passkey_name, "Firefox på Linux");
    assert_eq!(setup.count("user_account").await, 1);
    assert_eq!(setup.count("passkey").await, 1);
    assert_eq!(
        setup
            .count("registration_code WHERE used_at IS NOT NULL")
            .await,
        1
    );

    // Koden går ut medan dialogen är öppen: inget konto, och koden är fortfarande oanvänd.
    let code = setup
        .auth
        .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
        .await
        .unwrap();
    setup.advance(minutes(58));
    let started = setup
        .auth
        .start_new_account(&code.code.to_string(), "Bo Berg", "bo@example.se")
        .await
        .unwrap();
    setup.advance(minutes(3));
    let error = setup
        .finish(started, &mut setup.device())
        .await
        .unwrap_err();

    assert!(matches!(error, AuthError::CodeInvalid), "{error}");
    assert_eq!(setup.count("user_account").await, 1);
    assert_eq!(setup.count("passkey").await, 1);
    assert_eq!(
        setup.count("registration_code WHERE used_at IS NULL").await,
        1
    );
}

#[tokio::test]
async fn ceremony_state_is_used_once() {
    let setup = Setup::new().await;
    let mut device = setup.device();
    setup
        .create_account(&mut device, "Anna Andersson", "anna@example.se")
        .await;
    let started = setup.auth.start_login().unwrap();
    let response: Value = device
        .login(serde_json::to_value(&started.challenge).unwrap())
        .await;
    let credential = serde_json::from_value(response).unwrap();

    setup
        .auth
        .finish_login(&started.ceremony, &credential, false, None)
        .await
        .unwrap();
    let error = setup
        .auth
        .finish_login(&started.ceremony, &credential, false, None)
        .await
        .unwrap_err();

    assert!(matches!(error, AuthError::Expired), "{error}");
}

#[tokio::test]
async fn ceremony_state_expires_after_five_minutes() {
    let setup = Setup::new().await;
    let mut device = setup.device();
    setup
        .create_account(&mut device, "Anna Andersson", "anna@example.se")
        .await;

    let started = setup.auth.start_login().unwrap();
    let response = device
        .login(serde_json::to_value(&started.challenge).unwrap())
        .await;
    setup.advance(SignedDuration::from_secs(5 * 60 + 1));
    let error = setup
        .auth
        .finish_login(
            &started.ceremony,
            &serde_json::from_value(response).unwrap(),
            false,
            None,
        )
        .await
        .unwrap_err();

    assert!(matches!(error, AuthError::Expired), "{error}");

    // En registrering går ut på samma sätt.
    let code = setup
        .auth
        .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
        .await
        .unwrap();
    let started = setup
        .auth
        .start_new_account(&code.code.to_string(), "Bo Berg", "bo@example.se")
        .await
        .unwrap();
    setup.advance(SignedDuration::from_secs(5 * 60 + 1));
    let error = setup
        .finish(started, &mut setup.device())
        .await
        .unwrap_err();
    assert!(matches!(error, AuthError::Expired), "{error}");
}

#[tokio::test]
async fn account_events_are_recorded() {
    let setup = Setup::new().await;
    let mut first = setup.device();
    let mut second = setup.device();

    let anna = setup
        .create_account(&mut first, "Anna Andersson", "anna@example.se")
        .await;
    let added = setup.add_passkey(anna.user.id, &mut second).await;
    let (_, session) = setup.login(&mut first, false).await.unwrap();
    let session = setup.auth.session(&session.token).await.unwrap().unwrap();
    setup
        .auth
        .remove_passkey(&session, added.passkey_id)
        .await
        .unwrap();
    setup
        .auth
        .create_registration_code(CodeTarget::User(anna.user.id), Actor::Operator)
        .await
        .unwrap();

    let rows = sqlx::query(
        "SELECT kind, user_id, actor_id, via, passkey_name, at FROM account_event ORDER BY id",
    )
    .fetch_all(setup.auth.database().read())
    .await
    .unwrap();
    type Event = (String, Option<i64>, Option<i64>, Option<String>);
    let events: Vec<Event> = rows
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    let id = Some(anna.user.id.0);
    let s = |text: &str| Some(text.to_owned());
    assert_eq!(
        events,
        [
            ("registration_code_created".into(), None, None, None),
            ("account_created".into(), id, id, None),
            ("passkey_added".into(), id, id, s("registration_code")),
            ("registration_code_used".into(), id, id, None),
            ("passkey_added".into(), id, id, s("session")),
            ("passkey_removed".into(), id, id, None),
            ("registration_code_created".into(), id, None, None),
        ]
    );
    for row in &rows {
        let at: String = row.get(5);
        assert!(at.ends_with('Z') && at.len() == 20, "{at}");
    }
    let removed: Option<String> = rows[5].get(4);
    assert_eq!(removed.as_deref(), Some("Firefox på Linux 2"));

    for statement in [
        "UPDATE account_event SET kind = 'account_created'",
        "DELETE FROM account_event",
    ] {
        assert!(setup.execute(statement).await.is_err(), "{statement}");
    }
    assert_eq!(setup.count("account_event").await, 7);
}

// ---------- O10 och O18: bekräftelsen med passkey ----------

/// En begäran som har gått igenom kontrollen, utan databas.
pub fn authorize_request() -> crate::oauth::AuthorizeRequest {
    crate::oauth::AuthorizeRequest {
        client: crate::oauth::Client {
            id: "V1StGXR8_Z5jdHi6B-myT".to_owned(),
            name: Some("Claude Code".to_owned()),
            redirect_uris: vec!["http://localhost:5555/callback".to_owned()],
            created_at: "2026-12-22T10:00:00Z".parse().unwrap(),
        },
        redirect_uri: "http://localhost:5555/callback".to_owned(),
        state: Some("abc".to_owned()),
        scope: "read".to_owned(),
        resource: format!("{ORIGIN}/mcp"),
        code_challenge: "bwWFMyPfdG9qreDhH2lmftFx_dFeLDalzcT1gb_j68g".to_owned(),
    }
}

impl Setup {
    /// Sessionen för en ny inloggning med `device`.
    pub async fn session_of(&self, device: &mut SoftAuthenticator) -> Session {
        let (_, new) = self.login(device, false).await.unwrap();
        self.auth.session(&new.token).await.unwrap().unwrap()
    }

    /// Bekräftar `request` med `device` i `session`.
    pub async fn confirm(
        &self,
        session: &Session,
        device: &mut SoftAuthenticator,
        request: crate::oauth::AuthorizeRequest,
    ) -> Result<(PasskeyId, crate::oauth::AuthorizeRequest), AuthError> {
        let started = self.auth.start_confirm(session, request).await.unwrap();
        let response = device
            .login(serde_json::to_value(&started.challenge).unwrap())
            .await;
        self.auth
            .finish_confirm(
                session,
                &started.ceremony,
                &serde_json::from_value(response).unwrap(),
            )
            .await
    }
}

#[tokio::test]
async fn confirm_with_own_passkey() {
    let setup = Setup::new().await;
    let mut device = setup.device();
    let anna = setup
        .create_account(&mut device, "Anna Andersson", "anna@example.se")
        .await;
    let mut other_device = setup.device();
    let second = setup.add_passkey(anna.user.id, &mut other_device).await;
    let session = setup.session_of(&mut device).await;

    let started = setup
        .auth
        .start_confirm(&session, authorize_request())
        .await
        .unwrap();
    let challenge = serde_json::to_value(&started.challenge).unwrap();
    assert_eq!(
        challenge["publicKey"]["allowCredentials"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(challenge["publicKey"]["userVerification"], "required");
    assert!(challenge.get("mediation").is_none_or(Value::is_null));

    setup.advance(minutes(1));
    let (passkey, request) = setup
        .confirm(&session, &mut other_device, authorize_request())
        .await
        .unwrap();
    assert_eq!(passkey, second.passkey_id);
    assert_eq!(request, authorize_request());
    // Räknaren och senast använd sparas som vid en inloggning (krav P6).
    let row = sqlx::query("SELECT data, last_used_at FROM passkey WHERE id = ?")
        .bind(second.passkey_id.0)
        .fetch_one(setup.auth.database().read())
        .await
        .unwrap();
    let data: Value = serde_json::from_str(&row.get::<String, _>(0)).unwrap();
    assert!(data["cred"]["counter"].as_u64().unwrap() > 0, "{data}");
    assert!(row.get::<Option<String>, _>(1).is_some());
}

#[tokio::test]
async fn confirm_rejects_another_users_passkey() {
    let setup = Setup::new().await;
    let mut annas = setup.device();
    setup
        .create_account(&mut annas, "Anna Andersson", "anna@example.se")
        .await;
    let mut bos = setup.device();
    setup
        .create_account(&mut bos, "Bo Berg", "bo@example.se")
        .await;
    let session = setup.session_of(&mut annas).await;

    let started = setup
        .auth
        .start_confirm(&session, authorize_request())
        .await
        .unwrap();
    // Bos enhet svarar bara på en passkey i listan, så listan töms, som en webbläsare
    // som erbjuder alla passkeys.
    let mut challenge = serde_json::to_value(&started.challenge).unwrap();
    challenge["publicKey"]["allowCredentials"] = serde_json::json!([]);
    let response = bos.login(challenge).await;
    let error = setup
        .auth
        .finish_confirm(
            &session,
            &started.ceremony,
            &serde_json::from_value(response).unwrap(),
        )
        .await
        .unwrap_err();

    assert!(matches!(error, AuthError::NotUsersPasskey), "{error}");
}

#[tokio::test]
async fn confirm_rejects_a_copied_passkey() {
    let setup = Setup::new().await;
    let mut device = setup.device();
    setup
        .create_account(&mut device, "Anna Andersson", "anna@example.se")
        .await;
    let session = setup.session_of(&mut device).await;
    device.set_counter(0);

    let error = setup
        .confirm(&session, &mut device, authorize_request())
        .await
        .unwrap_err();

    assert!(matches!(error, AuthError::PossiblyCopied), "{error}");
}

#[tokio::test]
async fn confirm_is_bound_to_the_session() {
    let setup = Setup::new().await;
    let mut device = setup.device();
    setup
        .create_account(&mut device, "Anna Andersson", "anna@example.se")
        .await;
    let session = setup.session_of(&mut device).await;
    let other = setup.session_of(&mut device).await;

    let started = setup
        .auth
        .start_confirm(&session, authorize_request())
        .await
        .unwrap();
    let response = device
        .login(serde_json::to_value(&started.challenge).unwrap())
        .await;
    let error = setup
        .auth
        .finish_confirm(
            &other,
            &started.ceremony,
            &serde_json::from_value(response).unwrap(),
        )
        .await
        .unwrap_err();

    assert!(matches!(error, AuthError::Expired), "{error}");
}

#[tokio::test]
async fn confirm_expires_after_five_minutes() {
    let setup = Setup::new().await;
    let mut device = setup.device();
    setup
        .create_account(&mut device, "Anna Andersson", "anna@example.se")
        .await;
    let session = setup.session_of(&mut device).await;

    for (wait, expired) in [
        (minutes(5), false),
        (minutes(5) + SignedDuration::from_secs(1), true),
    ] {
        let started = setup
            .auth
            .start_confirm(&session, authorize_request())
            .await
            .unwrap();
        let response = device
            .login(serde_json::to_value(&started.challenge).unwrap())
            .await;
        setup.advance(wait);
        let result = setup
            .auth
            .finish_confirm(
                &session,
                &started.ceremony,
                &serde_json::from_value(response).unwrap(),
            )
            .await;
        assert_eq!(
            matches!(result, Err(AuthError::Expired)),
            expired,
            "{wait:?}: {result:?}"
        );
    }
}

/// Klockan flyttas till en dag i svensk tid, oavsett tid på dygnet och sommartid (krav Y5, Y7
/// och L1 i spec 005).
#[test]
fn clock_moved_to() {
    let day = jiff::civil::date(2026, 12, 22);
    for now in [
        // 00.30 och 23.30 svensk tid, vintertid.
        "2026-03-01T23:30:00Z",
        "2026-03-01T22:30:00Z",
        // 00.30 och 23.30 svensk tid, sommartid.
        "2026-07-01T22:30:00Z",
        "2026-07-02T21:30:00Z",
    ] {
        let clock = Clock::frozen_at(now.parse().unwrap()).moved_to(day);
        assert_eq!(clock.today(), day, "{now}");
    }
    let clock = Clock::frozen_at("2026-12-23T10:00:00Z".parse().unwrap()).moved_to(day);
    assert_eq!(clock.now(), "2026-12-22T10:00:00Z".parse().unwrap());
}
