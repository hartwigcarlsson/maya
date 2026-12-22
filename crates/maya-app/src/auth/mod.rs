//! Inloggningen i webben: server functions, cookien och `next`.
//!
//! Server functions under `/api/auth/` är öppna utan session (krav S10). De under `/api/`
//! släpps bara igenom av grinden med en giltig session.

pub mod browser;
pub mod ceremony;
pub mod client;
pub mod messages;

use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use webauthn_rs_proto::{
    CreationChallengeResponse, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse,
};

#[cfg(feature = "ssr")]
pub(crate) mod server;
#[cfg(feature = "ssr")]
pub use server::current_session;

/// Cookien med sessionens token (krav I4).
pub const SESSION_COOKIE: &str = "maya_session";

/// Varför en server function inte gick igenom. Skickas som text i `ServerFnError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    CodeMissing,
    CodeInvalid,
    CodeLocked,
    NameMissing,
    NameTooLong,
    EmailInvalid,
    EmailTaken,
    /// Tillståndet i P2 har gått ut, eller servern har startats om.
    Expired,
    UnknownPasskey,
    /// Passkeyn hör till en annan användare än den inloggade (krav O18 och W55).
    NotUsersPasskey,
    PossiblyCopied,
    LastPasskey,
    /// Begäran från programmet gäller inte längre (krav O10).
    InvalidRequest,
    /// Servern svarade inte.
    Unreachable,
    /// Övriga fel. Orsaken står i serverns logg.
    Failed,
}

const PROBLEMS: [(Problem, &str); 15] = [
    (Problem::CodeMissing, "code_missing"),
    (Problem::CodeInvalid, "code_invalid"),
    (Problem::CodeLocked, "code_locked"),
    (Problem::NameMissing, "name_missing"),
    (Problem::NameTooLong, "name_too_long"),
    (Problem::EmailInvalid, "email_invalid"),
    (Problem::EmailTaken, "email_taken"),
    (Problem::Expired, "expired"),
    (Problem::UnknownPasskey, "unknown_passkey"),
    (Problem::NotUsersPasskey, "not_users_passkey"),
    (Problem::InvalidRequest, "invalid_request"),
    (Problem::PossiblyCopied, "possibly_copied"),
    (Problem::LastPasskey, "last_passkey"),
    (Problem::Unreachable, "unreachable"),
    (Problem::Failed, "failed"),
];

impl Problem {
    pub fn code(self) -> &'static str {
        PROBLEMS
            .iter()
            .find(|(problem, _)| *problem == self)
            .map(|(_, code)| *code)
            .expect("alla finns i listan")
    }

    pub fn from_code(code: &str) -> Self {
        PROBLEMS
            .iter()
            .find(|(_, known)| *known == code)
            .map_or(Self::Failed, |(problem, _)| *problem)
    }

    /// Problemet bakom ett fel från en server function.
    pub fn of(error: &ServerFnError) -> Self {
        match error {
            ServerFnError::ServerError(code) => Self::from_code(code),
            ServerFnError::Request(_) => Self::Unreachable,
            _ => Self::Failed,
        }
    }

    pub fn into_error(self) -> ServerFnError {
        ServerFnError::ServerError(self.code().to_owned())
    }
}

/// En engångskod som gäller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeView {
    /// Koden i grupper om fyra.
    pub code: String,
    /// När koden slutar gälla, i svensk tid.
    pub expires_at: String,
    /// Användaren som koden ger en ny passkey, eller `None` för ett nytt konto.
    pub user: Option<UserView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserView {
    pub name: String,
    pub email: String,
    pub initials: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegistrationStart {
    pub ceremony: String,
    pub challenge: CreationChallengeResponse,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoginStart {
    pub ceremony: String,
    pub challenge: RequestChallengeResponse,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredView {
    pub passkey_name: String,
    /// Om registreringen skapade kontot.
    pub new_account: bool,
    /// Om registreringen gjordes med en engångskod, och därmed loggade in.
    pub with_code: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountView {
    pub user: UserView,
    /// När kontot skapades, i svensk tid.
    pub created_at: String,
    pub passkeys: Vec<PasskeyView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyView {
    pub id: i64,
    pub name: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    /// Om den aktuella sessionen loggade in med passkeyn.
    pub current: bool,
}

/// Sökvägen att gå till efter inloggningen. Bara en lokal sökväg som börjar med ett snedstreck
/// och inte med två godtas, annars `/` (krav I2).
pub fn safe_next(next: &str) -> String {
    let local = next.starts_with('/')
        && !next.starts_with("//")
        // Webbläsare läser `/\` som `//`.
        && !next.starts_with("/\\")
        && !next.chars().any(char::is_control);
    if local {
        next.to_owned()
    } else {
        "/".to_owned()
    }
}

/// `next` ur en rå query, avkodad en gång, så som grinden kodade den. leptos_router avkodar
/// query-värden två gånger, och då förstörs ett `%26` eller `%23` i den sparade begäran (risk R7).
/// Utan `next` en tom text.
pub fn next_from_query(query: &str) -> String {
    let query = query.strip_prefix('?').unwrap_or(query);
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "next")
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

/// Kontrollerar en engångskod och svarar med vad den gäller.
#[server(prefix = "/api/auth", endpoint = "check_code", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn check_code(code: String) -> Result<CodeView, ServerFnError> {
    server::check_code(code).await
}

/// Kontrollerar fälten och börjar skapa ett konto med en engångskod (krav W12).
#[server(prefix = "/api/auth", endpoint = "start_new_account", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn start_new_account(
    code: String,
    name: String,
    email: String,
) -> Result<RegistrationStart, ServerFnError> {
    server::start_new_account(code, name, email).await
}

/// Börjar lägga till en passkey hos användaren som engångskoden gäller.
#[server(prefix = "/api/auth", endpoint = "start_code_passkey", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn start_code_passkey(code: String) -> Result<RegistrationStart, ServerFnError> {
    server::start_code_passkey(code).await
}

/// Sparar passkeyn som webbläsaren skapade. Med en engångskod blir användaren inloggad med
/// den korta sessionen (krav W13).
#[server(prefix = "/api/auth", endpoint = "finish_registration", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn finish_registration(
    ceremony: String,
    credential: RegisterPublicKeyCredential,
) -> Result<RegisteredView, ServerFnError> {
    server::finish_registration(ceremony, credential).await
}

#[server(prefix = "/api/auth", endpoint = "start_login", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn start_login() -> Result<LoginStart, ServerFnError> {
    server::start_login().await
}

/// Kontrollerar inloggningen, sätter cookien och svarar med sökvägen att gå till.
#[server(prefix = "/api/auth", endpoint = "finish_login", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn finish_login(
    ceremony: String,
    credential: PublicKeyCredential,
    persistent: bool,
    next: String,
) -> Result<String, ServerFnError> {
    server::finish_login(ceremony, credential, persistent, next).await
}

/// Användaren som är inloggad, för toppmenyn. `None` utan session.
#[server(prefix = "/api/auth", endpoint = "current_user", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn current_user() -> Result<Option<UserView>, ServerFnError> {
    Ok(server::current_user())
}

/// Om det finns något konto, för meningen på `/skapa-konto` (krav W17).
#[server(prefix = "/api/auth", endpoint = "has_account", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn has_account() -> Result<bool, ServerFnError> {
    server::has_account().await
}

/// Den inloggade användarens konto och passkeys.
#[server(prefix = "/api", endpoint = "account", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn account() -> Result<AccountView, ServerFnError> {
    server::account().await
}

/// Börjar lägga till en passkey från den inloggade sessionen (krav W21).
#[server(prefix = "/api", endpoint = "start_passkey", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn start_passkey() -> Result<RegistrationStart, ServerFnError> {
    server::start_passkey().await
}

/// Tar bort en passkey och svarar med dess namn (krav W22).
/// En borttagen passkey och hur många AI-klienter som kopplades från med den (krav T7 och W49).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedView {
    pub name: String,
    pub disconnected: u64,
}

#[server(prefix = "/api", endpoint = "remove_passkey", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn remove_passkey(id: i64) -> Result<RemovedView, ServerFnError> {
    server::remove_passkey(id).await
}

/// Loggar ut. Ett vanligt formulär, så att det fungerar före hydration (krav I7 och W19).
/// Med `next` leder den till inloggningen med samma `next`, som "Byt konto" (krav W52).
#[server(prefix = "/api", endpoint = "logout", client = crate::auth::client::AuthClient)]
pub async fn logout(next: Option<String>) -> Result<(), ServerFnError> {
    server::logout(next).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_next_accepts_only_local_paths() {
        assert_eq!(safe_next("/konto"), "/konto");
        assert_eq!(safe_next("/konto?flik=2"), "/konto?flik=2");
        for unsafe_next in [
            "//example.com",
            "https://example.com",
            "konto",
            "",
            "/\\example.com",
            "/\nx",
        ] {
            assert_eq!(safe_next(unsafe_next), "/", "{unsafe_next:?}");
        }
    }

    #[test]
    fn next_from_query_decodes_once() {
        // Så som grinden skriver `next`, med värden som själva är kodade.
        let target = "/oauth/authorize?state=a%2Bb%26c%23d%2525&redirect_uri=http%3A%2F%2Flocalhost%3A5555%2Fcb%3Fx%3D1%26y%3D2";
        let query: String = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("next", target)
            .finish();
        assert_eq!(next_from_query(&query), target);
        assert_eq!(next_from_query(&format!("?{query}")), target);
        assert_eq!(next_from_query(&format!("utloggad&{query}")), target);
        assert_eq!(next_from_query("next=%2Fkonto"), "/konto");
        assert_eq!(next_from_query("utloggad"), "");
        assert_eq!(next_from_query(""), "");
    }

    #[test]
    fn problems_survive_the_round_trip() {
        for (problem, _) in PROBLEMS {
            assert_eq!(Problem::of(&problem.into_error()), problem);
        }
        assert_eq!(Problem::from_code("något annat"), Problem::Failed);
    }
}
