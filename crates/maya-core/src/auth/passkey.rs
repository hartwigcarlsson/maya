//! Passkeys: namn, lagring och borttagning.

use jiff::Timestamp;
use sqlx::{Sqlite, SqliteExecutor, Transaction};
use webauthn_rs::prelude::{CredentialID, Passkey, Uuid};

#[cfg(test)]
use super::base64url;
use super::{
    Actor, Auth, AuthError, Event, Session, User, UserId, db_time, event, parse_time, user,
};

/// En passkeys id i databasen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PasskeyId(pub i64);

/// En borttagen passkey: namnet och hur många AI-klienter som kopplades från (krav W49).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedPasskey {
    pub name: String,
    pub disconnected: u64,
}

/// En passkey som sidan Konto visar den.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasskeyInfo {
    pub id: PasskeyId,
    pub name: String,
    pub created_at: Timestamp,
    pub last_used_at: Option<Timestamp>,
}

/// Namnet efter webbläsare och system, till exempel "Firefox på Linux" (krav P4).
pub(super) fn base_name(user_agent: &str) -> String {
    let has = |part: &str| user_agent.contains(part);
    // Ordningen spelar roll: Edge och Chrome skriver också "Safari", och Edge skriver "Chrome".
    let browser = if has("Edg/") || has("EdgiOS/") || has("EdgA/") {
        Some("Edge")
    } else if has("Firefox/") || has("FxiOS/") {
        Some("Firefox")
    } else if has("Chrome/") || has("CriOS/") || has("Chromium/") {
        Some("Chrome")
    } else if has("Safari/") {
        Some("Safari")
    } else {
        None
    };
    let system = if has("iPhone") || has("iPad") {
        Some("iOS")
    } else if has("Android") {
        Some("Android")
    } else if has("Windows") {
        Some("Windows")
    } else if has("Mac OS X") || has("Macintosh") {
        Some("macOS")
    } else if has("CrOS") {
        Some("ChromeOS")
    } else if has("Linux") {
        Some("Linux")
    } else {
        None
    };
    match (browser, system) {
        (Some(browser), Some(system)) => format!("{browser} på {system}"),
        (Some(browser), None) => browser.to_owned(),
        (None, _) => "Passkey".to_owned(),
    }
}

/// `base`, eller `base` med den första lediga siffran från 2.
pub(super) fn unique_name(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|name| name == base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken.contains(name))
        .expect("det finns alltid ett ledigt nummer")
}

pub(super) async fn names(
    db: impl SqliteExecutor<'_>,
    user: UserId,
) -> Result<Vec<String>, AuthError> {
    Ok(
        sqlx::query_scalar!("SELECT name FROM passkey WHERE user_id = ?", user.0)
            .fetch_all(db)
            .await?,
    )
}

/// Användarens passkeys, för `excludeCredentials` (krav P5).
pub(super) async fn credential_ids(
    db: impl SqliteExecutor<'_>,
    user: UserId,
) -> Result<Vec<CredentialID>, AuthError> {
    Ok(sqlx::query_scalar!(
        "SELECT credential_id FROM passkey WHERE user_id = ? ORDER BY id",
        user.0
    )
    .fetch_all(db)
    .await?)
}

pub(super) async fn insert(
    tx: &mut Transaction<'static, Sqlite>,
    user: UserId,
    passkey: &Passkey,
    name: &str,
    now: Timestamp,
) -> Result<PasskeyId, AuthError> {
    let credential_id: &[u8] = passkey.cred_id().as_ref();
    let data = serde_json::to_string(passkey).expect("en passkey går alltid att serialisera");
    let created_at = db_time(now);
    let id = sqlx::query_scalar!(
        r#"INSERT INTO passkey (user_id, credential_id, data, name, created_at)
         VALUES (?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
        user.0,
        credential_id,
        data,
        name,
        created_at
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(PasskeyId(id))
}

/// Passkeyn med `credential_id`, om den hör till användaren med `user_handle`.
pub(super) async fn for_login(
    db: &sqlx::SqlitePool,
    user_handle: Uuid,
    credential_id: &[u8],
) -> Result<Option<(User, PasskeyId, Passkey)>, AuthError> {
    let Some(user) = user::by_handle(db, user_handle).await? else {
        return Ok(None);
    };
    let row = sqlx::query!(
        "SELECT id, data FROM passkey WHERE credential_id = ? AND user_id = ?",
        credential_id,
        user.id.0
    )
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let passkey = serde_json::from_str(&row.data)
        .map_err(|error| AuthError::Corrupt(format!("passkey {}: {error}", row.id)))?;
    Ok(Some((user, PasskeyId(row.id), passkey)))
}

/// Användarens passkeys med sina data, för `allowCredentials` i en bekräftelse (krav O18).
pub(super) async fn for_confirm(
    db: &sqlx::SqlitePool,
    user: UserId,
) -> Result<Vec<(PasskeyId, Passkey)>, AuthError> {
    let rows = sqlx::query!(
        "SELECT id, data FROM passkey WHERE user_id = ? ORDER BY id",
        user.0
    )
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|row| {
            let passkey = serde_json::from_str(&row.data)
                .map_err(|error| AuthError::Corrupt(format!("passkey {}: {error}", row.id)))?;
            Ok((PasskeyId(row.id), passkey))
        })
        .collect()
}

/// Sparar den nya räknaren och när passkeyn användes (krav P6).
pub(super) async fn record_use(
    tx: &mut Transaction<'static, Sqlite>,
    id: PasskeyId,
    passkey: &Passkey,
    now: Timestamp,
) -> Result<(), AuthError> {
    let data = serde_json::to_string(passkey).expect("en passkey går alltid att serialisera");
    let now = db_time(now);
    sqlx::query!(
        "UPDATE passkey SET data = ?, last_used_at = ? WHERE id = ?",
        data,
        now,
        id.0
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl Auth {
    /// Användarens passkeys, äldst först.
    pub async fn passkeys(&self, user: UserId) -> Result<Vec<PasskeyInfo>, AuthError> {
        let rows = sqlx::query!(
            "SELECT id, name, created_at, last_used_at FROM passkey WHERE user_id = ? ORDER BY id",
            user.0
        )
        .fetch_all(self.db.read())
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(PasskeyInfo {
                    id: PasskeyId(row.id),
                    name: row.name,
                    created_at: parse_time(&row.created_at)?,
                    last_used_at: row.last_used_at.as_deref().map(parse_time).transpose()?,
                })
            })
            .collect()
    }

    /// Tar bort en av den inloggade användarens passkeys, men aldrig den sista (krav P7).
    /// Sessionerna som loggade in med den avslutas, utom `current` (krav P8). Svarar med namnet.
    pub async fn remove_passkey(
        &self,
        current: &Session,
        passkey: PasskeyId,
    ) -> Result<RemovedPasskey, AuthError> {
        let user = current.user.id;
        let now = self.clock.now_seconds();
        let mut tx = self.db.begin_write().await?;
        let name = sqlx::query_scalar!(
            "SELECT name FROM passkey WHERE id = ? AND user_id = ?",
            passkey.0,
            user.0
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AuthError::PasskeyNotFound)?;
        let count = sqlx::query_scalar!("SELECT count(*) FROM passkey WHERE user_id = ?", user.0)
            .fetch_one(&mut *tx)
            .await?;
        if count <= 1 {
            return Err(AuthError::LastPasskey);
        }
        let current_hash = current.token_hash.as_slice();
        sqlx::query!(
            "DELETE FROM session WHERE passkey_id = ? AND token_hash != ?",
            passkey.0,
            current_hash
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM passkey WHERE id = ?", passkey.0)
            .execute(&mut *tx)
            .await?;
        // AI-klienter som fick tillgång med passkeyn kopplas från (krav T7).
        let disconnected = crate::oauth::end_grants_for_passkey(&mut tx, passkey, now)
            .await
            .map_err(|error| match error {
                crate::oauth::OAuthError::Database(error) => AuthError::Database(error),
                other => AuthError::Corrupt(other.to_string()),
            })?;
        let mut removed = Event::new("passkey_removed", user, Actor::User(user));
        removed.passkey = Some((passkey, name.clone()));
        event(&mut tx, now, removed).await?;
        tx.commit().await?;
        Ok(RemovedPasskey { name, disconnected })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::tests::{Setup, close};

    const UA: [(&str, &str); 9] = [
        (
            "Mozilla/5.0 (X11; Linux x86_64; rv:146.0) Gecko/20100101 Firefox/146.0",
            "Firefox på Linux",
        ),
        (
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36",
            "Chrome på Linux",
        ),
        (
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0",
            "Edge på Windows",
        ),
        (
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.2 Safari/605.1.15",
            "Safari på macOS",
        ),
        (
            "Mozilla/5.0 (iPhone; CPU iPhone OS 26_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.2 Mobile/15E148 Safari/604.1",
            "Safari på iOS",
        ),
        (
            "Mozilla/5.0 (iPhone; CPU iPhone OS 26_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/143.0.0.0 Mobile/15E148 Safari/604.1",
            "Chrome på iOS",
        ),
        (
            "Mozilla/5.0 (Linux; Android 16; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Mobile Safari/537.36",
            "Chrome på Android",
        ),
        (
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:146.0) Gecko/20100101 Firefox/146.0",
            "Firefox på Windows",
        ),
        ("curl/8.17.0", "Passkey"),
    ];

    #[test]
    fn passkey_name_follows_browser_and_system() {
        for (user_agent, name) in UA {
            assert_eq!(base_name(user_agent), name, "{user_agent}");
        }
    }

    #[test]
    fn passkey_name_gets_a_number_when_taken() {
        let taken = [
            "Firefox på Linux".to_owned(),
            "Firefox på Linux 2".to_owned(),
        ];

        assert_eq!(unique_name("Chrome på Linux", &taken), "Chrome på Linux");
        assert_eq!(
            unique_name("Firefox på Linux", &taken[..1]),
            "Firefox på Linux 2"
        );
        assert_eq!(
            unique_name("Firefox på Linux", &taken),
            "Firefox på Linux 3"
        );
    }

    #[tokio::test]
    async fn passkey_name_is_saved() {
        let setup = Setup::new().await;
        let anna = setup
            .create_account(&mut setup.device(), "Anna Andersson", "anna@example.se")
            .await;
        let second = setup.add_passkey(anna.user.id, &mut setup.device()).await;

        assert_eq!(second.passkey_name, "Firefox på Linux 2");
        let names: Vec<String> = setup
            .auth
            .passkeys(anna.user.id)
            .await
            .unwrap()
            .into_iter()
            .map(|passkey| passkey.name)
            .collect();
        assert_eq!(names, ["Firefox på Linux", "Firefox på Linux 2"]);
    }

    #[tokio::test]
    async fn exclude_existing_passkeys() {
        let setup = Setup::new().await;
        let mut first = setup.device();
        let anna = setup
            .create_account(&mut first, "Anna Andersson", "anna@example.se")
            .await;
        setup.add_passkey(anna.user.id, &mut setup.device()).await;

        let started = setup
            .auth
            .start_session_passkey(anna.user.id)
            .await
            .unwrap();

        let challenge = serde_json::to_value(&started.challenge).unwrap();
        let excluded: Vec<String> = challenge["publicKey"]["excludeCredentials"]
            .as_array()
            .unwrap()
            .iter()
            .map(|credential| credential["id"].as_str().unwrap().to_owned())
            .collect();
        let ids: Vec<String> =
            sqlx::query_scalar::<_, Vec<u8>>("SELECT credential_id FROM passkey ORDER BY id")
                .fetch_all(setup.auth.database().read())
                .await
                .unwrap()
                .iter()
                .map(|id| base64url(id))
                .collect();
        assert_eq!(excluded, ids);
        assert_eq!(excluded.len(), 2);
    }

    #[tokio::test]
    async fn remove_passkey_keeps_the_last_one() {
        let setup = Setup::new().await;
        let mut device = setup.device();
        let anna = setup
            .create_account(&mut device, "Anna Andersson", "anna@example.se")
            .await;
        let (_, session) = setup.login(&mut device, false).await.unwrap();
        let session = setup.auth.session(&session.token).await.unwrap().unwrap();

        let error = setup
            .auth
            .remove_passkey(&session, anna.passkey_id)
            .await
            .unwrap_err();

        assert!(matches!(error, AuthError::LastPasskey), "{error}");
        assert_eq!(setup.count("passkey").await, 1);
    }

    #[tokio::test]
    async fn remove_passkey_ends_its_sessions_except_the_current_one() {
        let setup = Setup::new().await;
        let (mut first, mut second) = (setup.device(), setup.device());
        let anna = setup
            .create_account(&mut first, "Anna Andersson", "anna@example.se")
            .await;
        let added = setup.add_passkey(anna.user.id, &mut second).await;

        let (_, current) = setup.login(&mut second, false).await.unwrap();
        let (_, other_with_second) = setup.login(&mut second, false).await.unwrap();
        let (_, with_first) = setup.login(&mut first, false).await.unwrap();
        let session = setup.auth.session(&current.token).await.unwrap().unwrap();
        assert_eq!(session.passkey_id, Some(added.passkey_id));

        let removed = setup
            .auth
            .remove_passkey(&session, added.passkey_id)
            .await
            .unwrap();

        assert_eq!(removed.name, "Firefox på Linux 2");
        let alive = async |token: &str| setup.auth.session(token).await.unwrap();
        let current = alive(&current.token).await.expect("den aktuella sessionen");
        assert_eq!(current.passkey_id, None);
        assert!(alive(&other_with_second.token).await.is_none());
        assert!(alive(&with_first.token).await.is_some());
        assert_eq!(setup.count("passkey").await, 1);
    }

    #[tokio::test]
    async fn remove_passkey_ends_its_grants() {
        use crate::oauth::tests::Fixture;

        let f = Fixture::new().await;
        let (anna, mut first) = f.user("Anna Andersson", "anna@example.se").await;
        let mut second = f.setup.device();
        let added = f.setup.add_passkey(anna.user.id, &mut second).await;
        let client = f.client(&["http://localhost:5555/callback"]).await;
        let other = f.client(&["http://localhost:5555/callback"]).await;
        let third = f.client(&["http://localhost:5555/callback"]).await;
        // Två godkännanden med den andra passkeyn och ett med den första.
        let with_second = crate::auth::Registered {
            passkey_id: added.passkey_id,
            ..anna.clone()
        };
        let (a, a_tokens) = f.tokens(&with_second, &client).await;
        let (b, _) = f.tokens(&with_second, &other).await;
        let (kept, kept_tokens) = f.tokens(&anna, &third).await;
        let (_, session) = f.setup.login(&mut first, false).await.unwrap();
        let session = f.setup.auth.session(&session.token).await.unwrap().unwrap();

        let removed = f
            .setup
            .auth
            .remove_passkey(&session, added.passkey_id)
            .await
            .unwrap();

        assert_eq!(removed.name, "Firefox på Linux 2");
        assert_eq!(removed.disconnected, 2);
        assert_eq!(f.end_reason(a).await.as_deref(), Some("passkey_removed"));
        assert_eq!(f.end_reason(b).await.as_deref(), Some("passkey_removed"));
        assert_eq!(f.end_reason(kept).await, None);
        assert!(
            f.oauth
                .access(&a_tokens.access_token)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            f.oauth
                .access(&kept_tokens.access_token)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn remove_passkey_of_another_user_is_not_found() {
        let setup = Setup::new().await;
        let mut device = setup.device();
        let anna = setup
            .create_account(&mut device, "Anna Andersson", "anna@example.se")
            .await;
        setup.add_passkey(anna.user.id, &mut setup.device()).await;
        let mut bos_device = setup.device();
        let bo = setup
            .create_account(&mut bos_device, "Bo Berg", "bo@example.se")
            .await;
        setup.add_passkey(bo.user.id, &mut setup.device()).await;
        let (_, session) = setup.login(&mut device, false).await.unwrap();
        let session = setup.auth.session(&session.token).await.unwrap().unwrap();

        let error = setup
            .auth
            .remove_passkey(&session, bo.passkey_id)
            .await
            .unwrap_err();

        assert!(matches!(error, AuthError::PasskeyNotFound), "{error}");
        assert_eq!(setup.count("passkey").await, 4);
    }

    #[tokio::test]
    async fn login_updates_counter_and_last_use() {
        let setup = Setup::new().await;
        let mut device = setup.device();
        let anna = setup
            .create_account(&mut device, "Anna Andersson", "anna@example.se")
            .await;
        assert_eq!(
            setup.auth.passkeys(anna.user.id).await.unwrap()[0].last_used_at,
            None
        );

        let (logged_in, _) = setup.login(&mut device, false).await.unwrap();

        assert_eq!(logged_in.user.id, anna.user.id);
        assert_eq!(logged_in.passkey_id, anna.passkey_id);
        let passkey = &setup.auth.passkeys(anna.user.id).await.unwrap()[0];
        assert!(close(passkey.last_used_at.unwrap(), setup.clock.now()));

        // Nästa inloggning kontrolleras mot den sparade räknaren, som nu är minst 2.
        setup.login(&mut device, false).await.unwrap();
        device.set_counter(0);
        let error = setup.login(&mut device, false).await.unwrap_err();
        assert!(matches!(error, AuthError::PossiblyCopied), "{error}");
    }

    #[tokio::test]
    async fn login_with_unknown_passkey_is_rejected() {
        let setup = Setup::new().await;
        let mut device = setup.device();
        setup
            .create_account(&mut device, "Anna Andersson", "anna@example.se")
            .await;
        // Som om passkeyn hade tagits bort på servern men fanns kvar på enheten.
        setup.execute("DELETE FROM session").await.unwrap();
        setup.execute("DELETE FROM passkey").await.unwrap();

        let error = setup.login(&mut device, false).await.unwrap_err();

        assert!(matches!(error, AuthError::UnknownPasskey), "{error}");
    }
}
