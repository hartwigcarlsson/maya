//! Sessioner: token, livslängd, uppslag och rensning.

use jiff::{SignedDuration, Timestamp};
use sqlx::{Sqlite, Transaction};

#[cfg(test)]
use super::random_bytes;
use super::{
    Auth, AuthError, PasskeyId, User, UserId, db_time, parse_time, random_token, sha256, user,
};

/// Utan "Håll mig inloggad" (krav I5).
pub const SHORT_LIFETIME: SignedDuration = SignedDuration::from_hours(12);
/// Med "Håll mig inloggad".
pub const LONG_LIFETIME: SignedDuration = SignedDuration::from_hours(30 * 24);
const TOKEN_BYTES: usize = 32;

/// En ny session. `token` går till cookien och sparas aldrig.
#[derive(Clone, Debug)]
pub struct NewSession {
    pub token: String,
    pub expires_at: Timestamp,
    pub persistent: bool,
}

/// En giltig session.
#[derive(Clone, Debug)]
pub struct Session {
    pub user: User,
    /// Passkeyn som sessionen loggade in med. `None` om den har tagits bort härifrån.
    pub passkey_id: Option<PasskeyId>,
    pub expires_at: Timestamp,
    pub(super) token_hash: Vec<u8>,
}

#[cfg(test)]
fn new_token() -> String {
    super::base64url(&random_bytes(TOKEN_BYTES))
}

pub(super) async fn insert(
    tx: &mut Transaction<'static, Sqlite>,
    user: UserId,
    passkey: PasskeyId,
    persistent: bool,
    now: Timestamp,
) -> Result<NewSession, AuthError> {
    let token = random_token(TOKEN_BYTES);
    let hash = sha256(token.as_bytes());
    let expires_at = now
        + if persistent {
            LONG_LIFETIME
        } else {
            SHORT_LIFETIME
        };
    let (created, expires) = (db_time(now), db_time(expires_at));
    sqlx::query!(
        "INSERT INTO session (token_hash, user_id, passkey_id, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?)",
        hash,
        user.0,
        passkey.0,
        created,
        expires
    )
    .execute(&mut **tx)
    .await?;
    Ok(NewSession {
        token,
        expires_at,
        persistent,
    })
}

pub(super) async fn delete(
    tx: &mut Transaction<'static, Sqlite>,
    token: &str,
) -> Result<(), AuthError> {
    let hash = sha256(token.as_bytes());
    sqlx::query!("DELETE FROM session WHERE token_hash = ?", hash)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl Auth {
    /// Sessionen för en token från cookien. En utgången session släpps aldrig igenom, även om
    /// den inte har raderats än (krav I8).
    pub async fn session(&self, token: &str) -> Result<Option<Session>, AuthError> {
        if token.is_empty() {
            return Ok(None);
        }
        let hash = sha256(token.as_bytes());
        let now = db_time(self.clock.now());
        let Some(row) = sqlx::query!(
            "SELECT user_id, passkey_id, expires_at FROM session
             WHERE token_hash = ? AND expires_at > ?",
            hash,
            now
        )
        .fetch_optional(self.db.read())
        .await?
        else {
            return Ok(None);
        };
        let user = user::by_id(self.db.read(), UserId(row.user_id))
            .await?
            .ok_or(AuthError::Corrupt(format!(
                "sessionen har användaren {}",
                row.user_id
            )))?;
        Ok(Some(Session {
            user,
            passkey_id: row.passkey_id.map(PasskeyId),
            expires_at: parse_time(&row.expires_at)?,
            token_hash: hash,
        }))
    }

    /// Loggar ut: sessionen raderas (krav I7).
    pub async fn end_session(&self, token: &str) -> Result<(), AuthError> {
        let mut tx = self.db.begin_write().await?;
        delete(&mut tx, token).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Raderar utgångna sessioner och svarar med hur många de var.
    pub async fn purge_expired_sessions(&self) -> Result<u64, AuthError> {
        let now = db_time(self.clock.now());
        let mut tx = self.db.begin_write().await?;
        let result = sqlx::query!("DELETE FROM session WHERE expires_at <= ?", now)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(result.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;
    use sqlx::Row;

    use super::*;
    use crate::auth::tests::{Setup, close};

    async fn logged_in(setup: &Setup, persistent: bool) -> NewSession {
        let mut device = setup.device();
        setup
            .create_account(&mut device, "Anna Andersson", "anna@example.se")
            .await;
        setup.login(&mut device, persistent).await.unwrap().1
    }

    #[tokio::test]
    async fn session_lookup_needs_the_right_token() {
        let setup = Setup::new().await;
        let session = logged_in(&setup, false).await;

        assert_eq!(session.token.len(), 43);
        assert!(
            session
                .token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "{}",
            session.token
        );
        let found = setup.auth.session(&session.token).await.unwrap().unwrap();
        assert_eq!(found.user.email, "anna@example.se");
        assert!(setup.auth.session(&new_token()).await.unwrap().is_none());
        assert!(setup.auth.session("").await.unwrap().is_none());

        let rows = sqlx::query("SELECT token_hash FROM session")
            .fetch_all(setup.auth.database().read())
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        let hash: Vec<u8> = rows[0].get(0);
        assert_eq!(hash, sha256(session.token.as_bytes()));
        assert_ne!(hash, session.token.as_bytes());
    }

    #[tokio::test]
    async fn session_lookup_fails_after_expiry_and_logout() {
        let setup = Setup::new().await;
        let session = logged_in(&setup, false).await;

        setup.advance(SignedDuration::from_hours(12) - SignedDuration::from_secs(1));
        assert!(setup.auth.session(&session.token).await.unwrap().is_some());
        setup.advance(SignedDuration::from_secs(1));
        assert!(setup.auth.session(&session.token).await.unwrap().is_none());

        let mut device = setup.device();
        let bo = setup
            .create_account(&mut device, "Bo Berg", "bo@example.se")
            .await;
        let (_, session) = setup.login(&mut device, false).await.unwrap();
        setup.auth.end_session(&session.token).await.unwrap();
        assert!(setup.auth.session(&session.token).await.unwrap().is_none());
        assert_eq!(
            setup
                .count(&format!("session WHERE user_id = {}", bo.user.id.0))
                .await,
            0
        );
    }

    #[tokio::test]
    async fn session_lookup_purge_removes_expired_rows() {
        let setup = Setup::new().await;
        logged_in(&setup, false).await;
        let mut device = setup.device();
        setup
            .create_account(&mut device, "Bo Berg", "bo@example.se")
            .await;
        setup.advance(SignedDuration::from_hours(11));
        setup.login(&mut device, true).await.unwrap();
        setup.advance(SignedDuration::from_hours(1));

        let purged = setup.auth.purge_expired_sessions().await.unwrap();

        assert_eq!(purged, 1);
        assert_eq!(setup.count("session").await, 1);
    }

    #[tokio::test]
    async fn session_lifetime_short_and_long() {
        let setup = Setup::new().await;
        let short = logged_in(&setup, false).await;
        let now = setup.clock.now_seconds();
        assert!(close(
            short.expires_at,
            now + SignedDuration::from_hours(12)
        ));
        assert!(!short.persistent);

        let mut device = setup.device();
        setup
            .create_account(&mut device, "Bo Berg", "bo@example.se")
            .await;
        let (_, long) = setup.login(&mut device, true).await.unwrap();
        assert!(close(
            long.expires_at,
            now + SignedDuration::from_hours(30 * 24)
        ));
        assert!(long.persistent);

        setup.advance(SignedDuration::from_hours(30 * 24 - 1));
        assert!(setup.auth.session(&long.token).await.unwrap().is_some());
        setup.advance(SignedDuration::from_hours(1));
        assert!(setup.auth.session(&long.token).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn session_login_replaces_the_old_token() {
        let setup = Setup::new().await;
        let mut device = setup.device();
        setup
            .create_account(&mut device, "Anna Andersson", "anna@example.se")
            .await;
        let (_, old) = setup.login(&mut device, false).await.unwrap();

        let started = setup.auth.start_login().unwrap();
        let response = device
            .login(serde_json::to_value(&started.challenge).unwrap())
            .await;
        let (_, new) = setup
            .auth
            .finish_login(
                &started.ceremony,
                &serde_json::from_value(response).unwrap(),
                false,
                Some(&old.token),
            )
            .await
            .unwrap();

        assert_ne!(new.token, old.token);
        assert!(setup.auth.session(&old.token).await.unwrap().is_none());
        assert!(setup.auth.session(&new.token).await.unwrap().is_some());
        assert_eq!(setup.count("session").await, 1);
    }
}
