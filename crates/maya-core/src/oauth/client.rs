//! Registrering av klienter enligt RFC 7591 (krav C1–C7).

use std::collections::VecDeque;

use icu_properties::{CodePointMapData, props::GeneralCategory};
use jiff::{SignedDuration, Timestamp};
use webauthn_rs::prelude::Url;

use super::{OAuth, OAuthError};
use crate::auth::{db_time, parse_time};

/// Högst så många adresser i en registrering (krav C2).
const MAX_REDIRECT_URIS: usize = 10;
/// Högst så många tecken i namnet (krav C4).
const MAX_NAME_CHARS: usize = 100;
/// Så många registreringar inom en timme stänger registreringen i en timme (krav C7).
const LIMIT: usize = 30;
const LIMIT_WINDOW: SignedDuration = SignedDuration::from_hours(1);

/// Det Maya läser ur en registrering. Övriga fält sparas inte (krav C4).
#[derive(Clone, Debug, Default)]
pub struct ClientRegistration {
    pub client_name: Option<String>,
    pub redirect_uris: Vec<String>,
}

/// En registrerad klient. Alla är publika (krav C3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    /// NanoID med 21 tecken (krav C5).
    pub id: String,
    /// Namnet rensat enligt C4, eller `None` om klienten inte uppgav något.
    pub name: Option<String>,
    pub redirect_uris: Vec<String>,
    pub created_at: Timestamp,
}

#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
    #[error("redirect_uris saknas, har för många adresser eller en adress som inte godtas")]
    InvalidRedirectUri,
    /// Gränsen i C7 är nådd.
    #[error("för många registreringar den senaste timmen")]
    TooMany,
    #[error(transparent)]
    OAuth(#[from] OAuthError),
}

impl From<sqlx::Error> for RegisterError {
    fn from(error: sqlx::Error) -> Self {
        Self::OAuth(error.into())
    }
}

/// Adresserna godtas om de är 1 till 10, och var och en är https utan fragment eller http till
/// loopback (krav C2).
pub fn check_redirect_uris(uris: &[String]) -> Result<(), RegisterError> {
    let valid = (1..=MAX_REDIRECT_URIS).contains(&uris.len())
        && uris.iter().all(|uri| redirect_uri_is_allowed(uri));
    if valid {
        Ok(())
    } else {
        Err(RegisterError::InvalidRedirectUri)
    }
}

fn redirect_uri_is_allowed(uri: &str) -> bool {
    let Ok(url) = uri.parse::<Url>() else {
        return false;
    };
    if url.fragment().is_some() || uri.contains('#') {
        return false;
    }
    match url.scheme() {
        "https" => url.host_str().is_some(),
        "http" => is_loopback(&url),
        _ => false,
    }
}

/// Om adressen går till den egna datorn: 127.0.0.1, [::1] eller localhost.
pub fn is_loopback(url: &Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
}

/// Namnet utan kontrolltecken och formattecken, med ett blanksteg mellan orden och högst 100
/// tecken. `None` om inget blir kvar (krav C4).
pub fn client_name(raw: &str) -> Option<String> {
    let categories = CodePointMapData::<GeneralCategory>::new();
    let kept: String = raw
        .chars()
        .filter(|c| !c.is_control() && categories.get(*c) != GeneralCategory::Format)
        .collect();
    let joined = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = joined.chars().take(MAX_NAME_CHARS).collect();
    let name = name.trim_end().to_owned();
    (!name.is_empty()).then_some(name)
}

/// Lyckade registreringar den senaste timmen, i serverns minne (krav C7).
#[derive(Debug, Default)]
pub struct RegistrationLimit {
    recent: VecDeque<Timestamp>,
    blocked_until: Option<Timestamp>,
    blocks: u32,
}

impl RegistrationLimit {
    /// Räknar en registrering vid `now`, eller svarar `TooMany` om registreringen är stängd.
    pub fn allow(&mut self, now: Timestamp) -> Result<(), RegisterError> {
        if self.blocked_until.is_some_and(|until| now < until) {
            return Err(RegisterError::TooMany);
        }
        self.blocked_until = None;
        while self
            .recent
            .front()
            .is_some_and(|first| now - *first >= LIMIT_WINDOW)
        {
            self.recent.pop_front();
        }
        self.recent.push_back(now);
        if self.recent.len() >= LIMIT {
            self.blocked_until = Some(now + LIMIT_WINDOW);
            self.recent.clear();
            self.blocks += 1;
            tracing::warn!(
                "registreringen av OAuth-klienter är stängd i en timme: {LIMIT} registreringar inom en timme"
            );
        }
        Ok(())
    }

    /// Hur många gånger registreringen har stängts.
    #[cfg(test)]
    pub fn blocks(&self) -> u32 {
        self.blocks
    }
}

impl OAuth {
    /// Registrerar en publik klient (krav C1–C7).
    pub async fn register(
        &self,
        registration: ClientRegistration,
    ) -> Result<Client, RegisterError> {
        check_redirect_uris(&registration.redirect_uris)?;
        let name = registration.client_name.as_deref().and_then(client_name);
        let now = self.clock().now_seconds();
        self.limit
            .lock()
            .expect("ingen panik med låset")
            .allow(now)?;
        let id = self.ids.next_nanoid();
        let uris = serde_json::to_string(&registration.redirect_uris)
            .expect("en lista med text går alltid att skriva som JSON");
        let created = db_time(now);
        let mut tx = self.db().begin_write().await?;
        sqlx::query!(
            "INSERT INTO oauth_client (id, name, redirect_uris, created_at) VALUES (?, ?, ?, ?)",
            id,
            name,
            uris,
            created
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        tracing::info!(client_id = id, "ny OAuth-klient registrerad");
        Ok(Client {
            id,
            name,
            redirect_uris: registration.redirect_uris,
            created_at: now,
        })
    }

    /// Klienten med `id`, eller `None` om den inte finns.
    pub async fn client(&self, id: &str) -> Result<Option<Client>, OAuthError> {
        let Some(row) = sqlx::query!(
            "SELECT id, name, redirect_uris, created_at FROM oauth_client WHERE id = ?",
            id
        )
        .fetch_optional(self.db().read())
        .await?
        else {
            return Ok(None);
        };
        let redirect_uris = serde_json::from_str(&row.redirect_uris)
            .map_err(|_| OAuthError::Corrupt(format!("klienten {id} har ogiltiga adresser")))?;
        Ok(Some(Client {
            id: row.id,
            name: row.name,
            redirect_uris,
            created_at: parse_time(&row.created_at)
                .map_err(|_| OAuthError::Corrupt(format!("klienten {id} har en ogiltig tid")))?,
        }))
    }
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, Timestamp};

    use super::*;
    use crate::oauth::tests::Fixture;

    fn uris(list: &[&str]) -> Vec<String> {
        list.iter().map(|uri| (*uri).to_owned()).collect()
    }

    #[test]
    fn accepts_https_and_loopback() {
        for uri in [
            "https://assistent.example.com/callback",
            "http://127.0.0.1:1234/cb",
            "http://[::1]/cb",
            "http://localhost:5555/callback",
        ] {
            assert!(check_redirect_uris(&uris(&[uri])).is_ok(), "{uri}");
        }
    }

    #[test]
    fn rejects_other_addresses() {
        for list in [
            uris(&["http://example.com/cb"]),
            uris(&["https://a.example/cb#x"]),
            uris(&["myapp://cb"]),
            uris(&["inte en adress"]),
            uris(&["http://localhost.example.com/cb"]),
            Vec::new(),
            (0..11).map(|n| format!("http://localhost/{n}")).collect(),
        ] {
            assert!(
                matches!(
                    check_redirect_uris(&list),
                    Err(RegisterError::InvalidRedirectUri)
                ),
                "{list:?}"
            );
        }
        assert!(
            check_redirect_uris(
                &(0..10)
                    .map(|n| format!("http://localhost/{n}"))
                    .collect::<Vec<_>>()
            )
            .is_ok()
        );
    }

    #[tokio::test]
    async fn every_client_is_public() {
        let f = Fixture::new().await;

        let client = f
            .oauth
            .register(ClientRegistration {
                client_name: Some("Claude Code".to_owned()),
                redirect_uris: uris(&["http://localhost:5555/callback"]),
            })
            .await
            .unwrap();

        assert_eq!(client.id.len(), 21);
        assert!(
            client
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
            "{}",
            client.id
        );
        assert_eq!(client.name.as_deref(), Some("Claude Code"));
        assert_eq!(client.redirect_uris, ["http://localhost:5555/callback"]);
        let stored = f.oauth.client(&client.id).await.unwrap().unwrap();
        assert_eq!(stored, client);
        // Bara namn, adresser och tid sparas: en hemlighet har ingen kolumn.
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info('oauth_client') ORDER BY cid")
                .fetch_all(f.setup.auth.database().read())
                .await
                .unwrap();
        assert_eq!(columns, ["id", "name", "redirect_uris", "created_at"]);
    }

    #[test]
    fn name_is_cleaned() {
        assert_eq!(
            client_name("  Claude\u{202E}  Code\u{7} ").as_deref(),
            Some("Claude Code")
        );
        assert_eq!(client_name("A\u{200B}B").as_deref(), Some("AB"));
        assert_eq!(client_name(&"x".repeat(101)).unwrap().chars().count(), 100);
        assert_eq!(client_name(&"å".repeat(101)).unwrap(), "å".repeat(100));
        assert_eq!(client_name(" \u{200B}\u{FEFF} \t"), None);
        assert_eq!(client_name(""), None);
    }

    #[test]
    fn limit_thirty_an_hour() {
        let start: Timestamp = "2026-12-22T10:00:00Z".parse().unwrap();
        let mut limit = RegistrationLimit::default();
        for n in 0..30 {
            assert!(limit.allow(start).is_ok(), "registrering {}", n + 1);
        }
        assert_eq!(limit.blocks(), 1);
        assert!(limit.allow(start).is_err());
        assert!(limit.allow(start + SignedDuration::from_mins(59)).is_err());
        assert!(limit.allow(start + SignedDuration::from_mins(60)).is_ok());
        assert_eq!(limit.blocks(), 1, "varningen loggas en gång");
    }

    #[test]
    fn limit_forgets_old_registrations() {
        let start: Timestamp = "2026-12-22T10:00:00Z".parse().unwrap();
        let mut limit = RegistrationLimit::default();
        for _ in 0..29 {
            limit.allow(start).unwrap();
        }
        let later = start + SignedDuration::from_mins(61);
        assert!(limit.allow(later).is_ok());
        assert!(limit.allow(later).is_ok());
        assert_eq!(limit.blocks(), 0);
    }

    #[tokio::test]
    async fn limit_applies_to_register() {
        let f = Fixture::new().await;
        let registration = || ClientRegistration {
            client_name: None,
            redirect_uris: uris(&["http://localhost/cb"]),
        };
        for _ in 0..30 {
            f.oauth.register(registration()).await.unwrap();
        }
        let error = f.oauth.register(registration()).await.unwrap_err();
        assert!(matches!(error, RegisterError::TooMany), "{error}");
        assert_eq!(f.setup.count("oauth_client").await, 30);
    }
}
