//! Godkännanden: tillgången en användare har gett en klient (krav T1, T7, T8 och D19).

use jiff::Timestamp;
use sqlx::{Sqlite, SqliteConnection, Transaction};

use webauthn_rs::prelude::PublicKeyCredential;

use super::{
    AuthorizeParams, AuthorizeRequest, Granted, OAuth, OAuthError, RequestError, SCOPE_READ,
    redirect_with,
};
use crate::auth::{AuthError, PasskeyId, Session, StartedConfirm, UserId, db_time, parse_time};

/// Varför en bekräftelse inte gav någon kod.
#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    /// Begäran gick inte igenom kontrollen i O6 och O7.
    #[error("begäran gäller inte")]
    Request(RequestError),
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    OAuth(#[from] OAuthError),
}

/// Ett godkännandes id, `oauth_grant.id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GrantId(pub i64);

/// Varför ett godkännande upphörde (krav T1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// Användaren kopplade från programmet på `/konto`.
    Revoked,
    PasskeyRemoved,
    CodeReuse,
    RefreshReuse,
    ClientLogout,
    Replaced,
    Expired,
}

impl EndReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Revoked => "revoked",
            Self::PasskeyRemoved => "passkey_removed",
            Self::CodeReuse => "code_reuse",
            Self::RefreshReuse => "refresh_reuse",
            Self::ClientLogout => "client_logout",
            Self::Replaced => "replaced",
            Self::Expired => "expired",
        }
    }
}

/// Ett godkännande som gäller, som kortet "AI-klienter" visar det (krav W47).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantInfo {
    pub id: GrantId,
    pub client_name: Option<String>,
    pub created_at: Timestamp,
    pub last_used_at: Option<Timestamp>,
    /// Passkeyn som bekräftade godkännandet, `None` om den är borttagen.
    pub passkey_name: Option<String>,
    /// `read` eller `read propose`, för kommentaren i kortet (krav W83).
    pub scope: String,
}

/// Skapar ett godkännande. Ett godkännande som gäller för samma användare och klient upphör
/// med orsaken `replaced` (krav T1).
pub(crate) async fn insert(
    tx: &mut Transaction<'static, Sqlite>,
    user: UserId,
    passkey: PasskeyId,
    request: &AuthorizeRequest,
    now: Timestamp,
) -> Result<GrantId, OAuthError> {
    let previous = sqlx::query_scalar!(
        "SELECT id FROM oauth_grant WHERE user_id = ? AND client_id = ? AND ended_at IS NULL",
        user.0,
        request.client.id
    )
    .fetch_all(&mut **tx)
    .await?;
    for id in previous {
        end(tx, GrantId(id), EndReason::Replaced, now).await?;
    }
    let created = db_time(now);
    let id = sqlx::query_scalar!(
        r#"INSERT INTO oauth_grant (user_id, client_id, scope, resource, passkey_id, created_at)
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id AS "id!""#,
        user.0,
        request.client.id,
        request.scope,
        request.resource,
        passkey.0,
        created
    )
    .fetch_one(&mut **tx)
    .await?;
    tracing::info!(
        user_id = user.0,
        grant_id = id,
        client_id = request.client.id,
        "nytt OAuth-godkännande"
    );
    Ok(GrantId(id))
}

/// Låter ett godkännande som gäller upphöra. Svarar `false` om det redan hade upphört.
pub(crate) async fn end(
    conn: &mut SqliteConnection,
    grant: GrantId,
    reason: EndReason,
    now: Timestamp,
) -> Result<bool, OAuthError> {
    let at = db_time(now);
    let reason_text = reason.as_str();
    let Some(row) = sqlx::query!(
        "UPDATE oauth_grant SET ended_at = ?, end_reason = ?
         WHERE id = ? AND ended_at IS NULL
         RETURNING user_id, client_id",
        at,
        reason_text,
        grant.0
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(false);
    };
    log_end(row.user_id, grant, &row.client_id, reason);
    Ok(true)
}

fn log_end(user_id: i64, grant: GrantId, client_id: &str, reason: EndReason) {
    let reason = reason.as_str();
    if matches!(reason, "code_reuse" | "refresh_reuse") {
        tracing::warn!(
            user_id,
            grant_id = grant.0,
            client_id,
            reason,
            "OAuth-godkännandet upphörde: en kod eller refresh token användes igen"
        );
    } else {
        tracing::info!(
            user_id,
            grant_id = grant.0,
            client_id,
            reason,
            "OAuth-godkännandet upphörde"
        );
    }
}

/// Låter godkännandena som bekräftades med `passkey` upphöra, i samma transaktion som passkeyn
/// tas bort (krav T7). Svarar med hur många det var.
pub(crate) async fn end_for_passkey(
    tx: &mut Transaction<'static, Sqlite>,
    passkey: PasskeyId,
    now: Timestamp,
) -> Result<u64, OAuthError> {
    let ids = sqlx::query_scalar!(
        "SELECT id FROM oauth_grant WHERE passkey_id = ? AND ended_at IS NULL",
        passkey.0
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut ended = 0;
    for id in ids {
        if end(tx, GrantId(id), EndReason::PasskeyRemoved, now).await? {
            ended += 1;
        }
    }
    Ok(ended)
}

impl OAuth {
    /// Kontrollerar begäran på nytt och börjar bekräftelsen med passkey (krav O10).
    pub async fn start_grant(
        &self,
        session: &Session,
        params: &AuthorizeParams,
    ) -> Result<StartedConfirm, GrantError> {
        let request = self
            .check_request(params)
            .await
            .map_err(GrantError::Request)?;
        Ok(self.auth.start_confirm(session, request).await?)
    }

    /// Kontrollerar passkeyn och skapar godkännandet och koden för begäran i tillståndet,
    /// aldrig för värden från webbläsaren (krav O10, O12 och O18).
    pub async fn finish_grant(
        &self,
        session: &Session,
        ceremony: &str,
        credential: &PublicKeyCredential,
    ) -> Result<Granted, GrantError> {
        let (passkey, request) = self
            .auth
            .finish_confirm(session, ceremony, credential)
            .await?;
        Ok(self.grant(session.user.id, passkey, &request).await?)
    }

    /// Skapar ett godkännande efter en bekräftelse med passkey och svarar med adressen med
    /// koden (krav O10 och O12).
    pub async fn grant(
        &self,
        user: UserId,
        passkey: PasskeyId,
        request: &AuthorizeRequest,
    ) -> Result<Granted, OAuthError> {
        let now = self.clock().now_seconds();
        let mut tx = self.db().begin_write().await?;
        let grant = insert(&mut tx, user, passkey, request, now).await?;
        tx.commit().await?;
        Ok(self.granted(grant, request))
    }

    /// Koden för ett nytt godkännande, och adressen till klienten med den.
    pub(crate) fn granted(&self, grant: GrantId, request: &AuthorizeRequest) -> Granted {
        let code = self.issue_code(grant, request);
        let location = redirect_with(
            &request.redirect_uri,
            &[
                ("code", Some(&code)),
                ("state", request.state.as_deref()),
                ("iss", Some(&self.issuer)),
            ],
        );
        Granted { grant, location }
    }

    /// Användarens godkännanden som gäller, med den senast givna först (krav W47).
    pub async fn grants(&self, user: UserId) -> Result<Vec<GrantInfo>, OAuthError> {
        let rows = sqlx::query!(
            r#"SELECT g.id AS "id!", c.name AS client_name, g.created_at, g.last_used_at,
                      p.name AS "passkey_name?", g.scope
               FROM oauth_grant g
               JOIN oauth_client c ON c.id = g.client_id
               LEFT JOIN passkey p ON p.id = g.passkey_id
               WHERE g.user_id = ? AND g.ended_at IS NULL
               ORDER BY g.created_at DESC, g.id DESC"#,
            user.0
        )
        .fetch_all(self.db().read())
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(GrantInfo {
                    id: GrantId(row.id),
                    client_name: row.client_name,
                    created_at: time(&row.created_at)?,
                    last_used_at: row.last_used_at.as_deref().map(time).transpose()?,
                    passkey_name: row.passkey_name,
                    scope: row.scope,
                })
            })
            .collect()
    }

    /// Om användaren har en tillgång som gäller med bara `read` för klienten, för ingressen på
    /// sidan "Ge tillgång" (krav W82).
    pub async fn reads_only(&self, user: UserId, client_id: &str) -> Result<bool, OAuthError> {
        let found = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM oauth_grant
                   WHERE user_id = ? AND client_id = ? AND ended_at IS NULL AND scope = ?
               ) AS "found!: bool""#,
            user.0,
            client_id,
            SCOPE_READ
        )
        .fetch_one(self.db().read())
        .await?;
        Ok(found)
    }

    /// Användaren kopplar från ett program (krav W48). Ett godkännande som hör till en annan
    /// användare eller redan har upphört ger `NotFound`.
    pub async fn disconnect(&self, user: UserId, grant: GrantId) -> Result<GrantInfo, OAuthError> {
        let info = self
            .grants(user)
            .await?
            .into_iter()
            .find(|info| info.id == grant)
            .ok_or(OAuthError::NotFound)?;
        let now = self.clock().now_seconds();
        let mut tx = self.db().begin_write().await?;
        if !end(&mut tx, grant, EndReason::Revoked, now).await? {
            return Err(OAuthError::NotFound);
        }
        tx.commit().await?;
        Ok(info)
    }
}

fn time(text: &str) -> Result<Timestamp, OAuthError> {
    parse_time(text).map_err(|_| OAuthError::Corrupt(format!("ogiltig tid {text:?}")))
}
