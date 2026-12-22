//! Koder och tokens: utbyte, refresh, återkallning, uppslag och rensning (krav O12–O17, T2–T6
//! och D19).

use jiff::{SignedDuration, Timestamp};
use sqlx::{Sqlite, Transaction};

use super::{
    AuthorizeRequest, OAuth, OAuthError,
    grant::{self, EndReason, GrantId},
    pkce,
};
use crate::auth::{UserId, db_time, random_token, sha256};

/// 32 slumpade byte i base64url (krav O12 och T2).
const TOKEN_BYTES: usize = 32;
const CODE_LIFETIME: SignedDuration = SignedDuration::from_mins(5);
const ACCESS_LIFETIME: SignedDuration = SignedDuration::from_mins(60);
const REFRESH_LIFETIME: SignedDuration = SignedDuration::from_hours(30 * 24);
/// Ett godkännande som är yngre än så får behålla sin kod utan refresh token (krav T6).
const GRANT_GRACE: SignedDuration = SignedDuration::from_mins(10);
/// När ett godkännande senast användes skrivs högst så ofta (krav D19).
const LAST_USED_INTERVAL: SignedDuration = SignedDuration::from_mins(1);

/// En kod i serverns minne, bunden till klienten, adressen, PKCE, scope, resursen och
/// godkännandet (krav O12).
#[derive(Debug)]
pub(super) struct Code {
    client_id: String,
    code_challenge: String,
    resource: String,
    grant: GrantId,
    issued_at: Timestamp,
    /// En använd kod ligger kvar tills den går ut, så att en andra användning syns (O14).
    used: bool,
}

/// Ett lyckat svar från `/oauth/token` (krav O15).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
    pub scope: String,
}

/// En giltig access token: användaren och godkännandet den hör till (krav M11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub user: UserId,
    pub grant: GrantId,
    pub client_id: String,
    pub scope: String,
}

/// Vad rensningen raderade och lät upphöra (krav T6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Purged {
    pub sessions: u64,
    pub tokens: u64,
    pub expired_grants: u64,
}

/// Fel från `/oauth/token` enligt OAuth 2.1 avsnitt 3.2.4, RFC 6749 avsnitt 5.2 och RFC 8707.
#[derive(Debug, thiserror::Error)]
pub enum TokenError {
    #[error("invalid_request")]
    InvalidRequest,
    #[error("invalid_client")]
    InvalidClient,
    #[error("invalid_grant")]
    InvalidGrant,
    #[error("invalid_scope")]
    InvalidScope,
    #[error("invalid_target")]
    InvalidTarget,
    #[error("unsupported_grant_type")]
    UnsupportedGrantType,
    #[error(transparent)]
    Server(#[from] OAuthError),
}

impl From<sqlx::Error> for TokenError {
    fn from(error: sqlx::Error) -> Self {
        Self::Server(error.into())
    }
}

impl TokenError {
    /// Koden i fältet `error`. Ett fel i servern har ingen, och blir 500.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidClient => "invalid_client",
            Self::InvalidGrant => "invalid_grant",
            Self::InvalidScope => "invalid_scope",
            Self::InvalidTarget => "invalid_target",
            Self::UnsupportedGrantType => "unsupported_grant_type",
            Self::Server(_) => "server_error",
        }
    }
}

/// Sparar ett nytt par tokens för `grant`.
async fn insert_tokens(
    tx: &mut Transaction<'static, Sqlite>,
    grant: GrantId,
    scope: &str,
    now: Timestamp,
) -> Result<Tokens, OAuthError> {
    let access_token = random_token(TOKEN_BYTES);
    let refresh_token = random_token(TOKEN_BYTES);
    let created = db_time(now);
    for (token, kind, lifetime) in [
        (&access_token, "access", ACCESS_LIFETIME),
        (&refresh_token, "refresh", REFRESH_LIFETIME),
    ] {
        let hash = sha256(token.as_bytes());
        let expires = db_time(now + lifetime);
        sqlx::query!(
            "INSERT INTO oauth_token (token_hash, grant_id, kind, created_at, expires_at)
             VALUES (?, ?, ?, ?, ?)",
            hash,
            grant.0,
            kind,
            created,
            expires
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(Tokens {
        access_token,
        refresh_token,
        expires_in: ACCESS_LIFETIME.as_secs(),
        scope: scope.to_owned(),
    })
}

/// Om scope i ett anrop ryms i godkännandets (krav O16).
fn scope_within(requested: Option<&str>, granted: &str) -> bool {
    requested.is_none_or(|requested| {
        requested
            .split_whitespace()
            .all(|scope| granted.split_whitespace().any(|g| g == scope))
    })
}

impl OAuth {
    /// En ny kod för ett godkännande (krav O12).
    pub(super) fn issue_code(&self, grant: GrantId, request: &AuthorizeRequest) -> String {
        let code = random_token(TOKEN_BYTES);
        let now = self.clock().now();
        let mut codes = self.codes.lock().expect("ingen panik med låset");
        codes.retain(|_, code| now - code.issued_at <= CODE_LIFETIME);
        codes.insert(
            sha256(code.as_bytes()),
            Code {
                client_id: request.client.id.clone(),
                code_challenge: request.code_challenge.clone(),
                resource: request.resource.clone(),
                grant,
                issued_at: now,
                used: false,
            },
        );
        code
    }

    async fn ensure_client(&self, client_id: &str) -> Result<(), TokenError> {
        match self.client(client_id).await? {
            Some(_) => Ok(()),
            None => Err(TokenError::InvalidClient),
        }
    }

    /// Byter en kod mot tokens (krav O13 och O14).
    pub async fn exchange_code(
        &self,
        code: &str,
        client_id: &str,
        code_verifier: &str,
        resource: Option<&str>,
    ) -> Result<Tokens, TokenError> {
        self.ensure_client(client_id).await?;
        let now = self.clock().now();
        let grant = {
            let mut codes = self.codes.lock().expect("ingen panik med låset");
            let hash = sha256(code.as_bytes());
            let Some(found) = codes.get_mut(&hash) else {
                return Err(TokenError::InvalidGrant);
            };
            if now - found.issued_at > CODE_LIFETIME {
                codes.remove(&hash);
                return Err(TokenError::InvalidGrant);
            }
            if found.used {
                Err(found.grant)
            } else {
                if found.client_id != client_id
                    || !pkce::verify(code_verifier, &found.code_challenge)
                {
                    return Err(TokenError::InvalidGrant);
                }
                if resource.is_some_and(|r| !self.is_resource(r) || found.resource != self.resource)
                {
                    return Err(TokenError::InvalidTarget);
                }
                found.used = true;
                Ok(found.grant)
            }
        };
        let now = self.clock().now_seconds();
        let mut tx = self.db().begin_write().await?;
        let grant = match grant {
            Ok(grant) => grant,
            Err(reused) => {
                grant::end(&mut tx, reused, EndReason::CodeReuse, now).await?;
                tx.commit().await?;
                return Err(TokenError::InvalidGrant);
            }
        };
        let scope = sqlx::query_scalar!(
            "SELECT scope FROM oauth_grant WHERE id = ? AND ended_at IS NULL",
            grant.0
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(TokenError::InvalidGrant)?;
        let tokens = insert_tokens(&mut tx, grant, &scope, now).await?;
        tx.commit().await?;
        Ok(tokens)
    }

    /// Byter en refresh token mot ett nytt par. En utbytt token som används igen gör att
    /// godkännandet upphör (krav O16 och T4).
    pub async fn refresh(
        &self,
        refresh_token: &str,
        client_id: &str,
        scope: Option<&str>,
    ) -> Result<Tokens, TokenError> {
        self.ensure_client(client_id).await?;
        let hash = sha256(refresh_token.as_bytes());
        let now = self.clock().now_seconds();
        let now_text = db_time(now);
        let mut tx = self.db().begin_write().await?;
        let Some(row) = sqlx::query!(
            r#"SELECT t.grant_id, t.expires_at, t.used_at, g.client_id, g.scope,
                      g.ended_at IS NOT NULL AS "ended!: bool"
               FROM oauth_token t JOIN oauth_grant g ON g.id = t.grant_id
               WHERE t.token_hash = ? AND t.kind = 'refresh'"#,
            hash
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Err(TokenError::InvalidGrant);
        };
        let grant = GrantId(row.grant_id);
        if row.client_id != client_id || row.ended {
            return Err(TokenError::InvalidGrant);
        }
        if row.used_at.is_some() {
            grant::end(&mut tx, grant, EndReason::RefreshReuse, now).await?;
            tx.commit().await?;
            return Err(TokenError::InvalidGrant);
        }
        if row.expires_at <= now_text {
            return Err(TokenError::InvalidGrant);
        }
        if !scope_within(scope, &row.scope) {
            return Err(TokenError::InvalidScope);
        }
        sqlx::query!(
            "UPDATE oauth_token SET used_at = ? WHERE token_hash = ?",
            now_text,
            hash
        )
        .execute(&mut *tx)
        .await?;
        let tokens = insert_tokens(&mut tx, grant, &row.scope, now).await?;
        tx.commit().await?;
        Ok(tokens)
    }

    /// Återkallar en token (krav O17). En okänd token, eller en som hör till en annan klient,
    /// ändrar inget.
    pub async fn revoke(&self, token: &str, client_id: &str) -> Result<(), OAuthError> {
        let hash = sha256(token.as_bytes());
        let now = self.clock().now_seconds();
        let mut tx = self.db().begin_write().await?;
        let Some(row) = sqlx::query!(
            "SELECT t.grant_id, t.kind, g.client_id
             FROM oauth_token t JOIN oauth_grant g ON g.id = t.grant_id
             WHERE t.token_hash = ?",
            hash
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(());
        };
        if row.client_id != client_id {
            return Ok(());
        }
        if row.kind == "refresh" {
            grant::end(&mut tx, GrantId(row.grant_id), EndReason::ClientLogout, now).await?;
        } else {
            sqlx::query!("DELETE FROM oauth_token WHERE token_hash = ?", hash)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Användaren och godkännandet för en access token som gäller, för resursen `/mcp`
    /// (krav T3, T5 och M9). När godkännandet senast användes skrivs högst en gång i minuten.
    pub async fn access(&self, token: &str) -> Result<Option<Access>, OAuthError> {
        let hash = sha256(token.as_bytes());
        let now = self.clock().now_seconds();
        let now_text = db_time(now);
        let Some(row) = sqlx::query!(
            "SELECT g.id, g.user_id, g.client_id, g.scope, g.last_used_at
             FROM oauth_token t JOIN oauth_grant g ON g.id = t.grant_id
             WHERE t.token_hash = ? AND t.kind = 'access' AND t.expires_at > ?
               AND g.ended_at IS NULL AND g.resource = ?",
            hash,
            now_text,
            self.resource
        )
        .fetch_optional(self.db().read())
        .await?
        else {
            return Ok(None);
        };
        let stale = row.last_used_at.as_deref().is_none_or(|last| {
            last.parse::<Timestamp>()
                .is_ok_and(|last| now - last >= LAST_USED_INTERVAL)
        });
        if stale {
            let mut tx = self.db().begin_write().await?;
            sqlx::query!(
                "UPDATE oauth_grant SET last_used_at = ? WHERE id = ?",
                now_text,
                row.id
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
        }
        Ok(Some(Access {
            user: UserId(row.user_id),
            grant: GrantId(row.id),
            client_id: row.client_id,
            scope: row.scope,
        }))
    }

    /// Rensningen när servern startar och varje timme (krav T6 och I8 i spec 002): utgångna
    /// sessioner, godkännanden utan giltig refresh token, och tokens som har gått ut eller
    /// hör till ett upphört godkännande. En utbytt refresh token ligger kvar tills den skulle
    /// ha gått ut, så att en återanvändning alltid syns (O16).
    pub async fn purge(&self) -> Result<Purged, OAuthError> {
        let sessions = self
            .auth
            .purge_expired_sessions()
            .await
            .map_err(|error| OAuthError::Corrupt(format!("sessionerna: {error}")))?;
        let now = self.clock().now_seconds();
        let now_text = db_time(now);
        let grace = db_time(now - GRANT_GRACE);
        let mut tx = self.db().begin_write().await?;
        let stale = sqlx::query_scalar!(
            "SELECT g.id FROM oauth_grant g
             WHERE g.ended_at IS NULL AND g.created_at <= ?
               AND NOT EXISTS (SELECT 1 FROM oauth_token t
                               WHERE t.grant_id = g.id AND t.kind = 'refresh'
                                 AND t.used_at IS NULL AND t.expires_at > ?)",
            grace,
            now_text
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut expired_grants = 0;
        for id in stale {
            if grant::end(&mut tx, GrantId(id), EndReason::Expired, now).await? {
                expired_grants += 1;
            }
        }
        let tokens = sqlx::query!(
            "DELETE FROM oauth_token
             WHERE expires_at <= ?
                OR grant_id IN (SELECT id FROM oauth_grant WHERE ended_at IS NOT NULL)",
            now_text
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(Purged {
            sessions,
            tokens,
            expired_grants,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oauth::SCOPE_READ;

    #[test]
    fn scope_must_fit_the_grant() {
        assert!(scope_within(None, SCOPE_READ));
        assert!(scope_within(Some("read"), SCOPE_READ));
        assert!(!scope_within(Some("read write"), SCOPE_READ));
        assert!(!scope_within(Some("write"), SCOPE_READ));
    }
}
