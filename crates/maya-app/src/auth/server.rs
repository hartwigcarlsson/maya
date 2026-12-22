//! Serverdelen av inloggningens server functions: kärnan, cookien och loggen (krav I9).

use http::{HeaderValue, StatusCode, header, request::Parts};
use leptos::prelude::*;
use leptos_axum::ResponseOptions;
use maya_core::auth::{
    Auth, AuthError, CodeTargetInfo, FieldError, NewSession, PasskeyId, Session, Url, User,
};
use tracing::{error, info, warn};
use webauthn_rs_proto::{PublicKeyCredential, RegisterPublicKeyCredential};

use super::{
    AccountView, CodeView, LoginStart, PasskeyView, Problem, RegisteredView, RegistrationStart,
    RemovedView, SESSION_COOKIE, UserView, safe_next,
};
use crate::time;

/// Med "Håll mig inloggad" (krav I5): 30 dagar.
const LONG_MAX_AGE: i64 = 30 * 24 * 60 * 60;
/// Dit utloggningen leder. Sidan visar "Du är utloggad."
const LOGGED_OUT: &str = "/logga-in?utloggad";

/// Sessionen som grinden släppte igenom anropet med. `None` på de öppna vägarna utan session.
pub fn current_session() -> Option<Session> {
    use_context::<Parts>()?.extensions.get::<Session>().cloned()
}

fn auth() -> Auth {
    expect_context::<Auth>()
}

/// Gränssnittets fel för ett fel i kärnan. Det som inte är användarens fel loggas.
pub(crate) fn problem(error: AuthError) -> ServerFnError {
    let problem = match error {
        AuthError::Field(FieldError::CodeMissing) => Problem::CodeMissing,
        AuthError::Field(FieldError::NameMissing) => Problem::NameMissing,
        AuthError::Field(FieldError::NameTooLong) => Problem::NameTooLong,
        AuthError::Field(FieldError::EmailInvalid) => Problem::EmailInvalid,
        AuthError::Field(FieldError::EmailTaken) => Problem::EmailTaken,
        AuthError::CodeInvalid => Problem::CodeInvalid,
        AuthError::CodeLocked => Problem::CodeLocked,
        AuthError::Expired => Problem::Expired,
        AuthError::UnknownPasskey => Problem::UnknownPasskey,
        AuthError::NotUsersPasskey => Problem::NotUsersPasskey,
        AuthError::PossiblyCopied => Problem::PossiblyCopied,
        AuthError::LastPasskey => Problem::LastPasskey,
        AuthError::PasskeyNotFound => Problem::Failed,
        AuthError::Ceremony(ceremony) => {
            warn!("WebAuthn nekade: {ceremony}");
            Problem::Failed
        }
        other @ (AuthError::Database(_) | AuthError::Corrupt(_)) => {
            error!("{other}");
            Problem::Failed
        }
    };
    problem.into_error()
}

pub(crate) fn user_view(user: &User) -> UserView {
    UserView {
        name: user.name.clone(),
        email: user.email.clone(),
        initials: user.initials(),
    }
}

fn session_or_unauthorized() -> Result<Session, ServerFnError> {
    // Grinden släpper inte igenom anrop till /api/ utan session, så det här händer inte.
    current_session().ok_or_else(|| Problem::Failed.into_error())
}

/// Token i webbläsarens cookie, om den har någon.
fn cookie_token() -> Option<String> {
    let parts = use_context::<Parts>()?;
    axum_extra::extract::CookieJar::from_headers(&parts.headers)
        .get(SESSION_COOKIE)
        .map(|cookie| cookie.value().to_owned())
}

/// Cookien för en ny session (krav I4 och I5). Utan `Max-Age` försvinner den när
/// webbläsaren stängs.
pub fn session_cookie(token: &str, persistent: bool, secure: bool) -> String {
    let mut cookie = format!("{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/");
    if secure {
        cookie.push_str("; Secure");
    }
    if persistent {
        cookie.push_str(&format!("; Max-Age={LONG_MAX_AGE}"));
    }
    cookie
}

/// Tar bort cookien.
fn removed_cookie(secure: bool) -> String {
    let mut cookie = format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

fn secure() -> bool {
    use_context::<Url>().is_some_and(|url| url.scheme() == "https")
}

fn set_cookie(value: &str) {
    if let Some(response) = use_context::<ResponseOptions>() {
        response.append_header(
            header::SET_COOKIE,
            HeaderValue::from_str(value).expect("cookien är giltig"),
        );
    }
}

fn start_session(session: &NewSession) {
    set_cookie(&session_cookie(
        &session.token,
        session.persistent,
        secure(),
    ));
}

pub fn current_user() -> Option<UserView> {
    current_session().map(|session| user_view(&session.user))
}

pub async fn has_account() -> Result<bool, ServerFnError> {
    auth().has_users().await.map_err(problem)
}

pub async fn check_code(code: String) -> Result<CodeView, ServerFnError> {
    let check = auth()
        .check_registration_code(&code)
        .await
        .map_err(problem)?;
    Ok(CodeView {
        code: check.code.to_string(),
        expires_at: time::to_minute(check.expires_at),
        user: match &check.target {
            CodeTargetInfo::NewAccount => None,
            CodeTargetInfo::User(user) => Some(user_view(user)),
        },
    })
}

pub async fn start_new_account(
    code: String,
    name: String,
    email: String,
) -> Result<RegistrationStart, ServerFnError> {
    let started = auth()
        .start_new_account(&code, &name, &email)
        .await
        .map_err(problem)?;
    Ok(RegistrationStart {
        ceremony: started.ceremony,
        challenge: started.challenge,
    })
}

pub async fn start_code_passkey(code: String) -> Result<RegistrationStart, ServerFnError> {
    let started = auth().start_code_passkey(&code).await.map_err(problem)?;
    Ok(RegistrationStart {
        ceremony: started.ceremony,
        challenge: started.challenge,
    })
}

pub async fn finish_registration(
    ceremony: String,
    credential: RegisterPublicKeyCredential,
) -> Result<RegisteredView, ServerFnError> {
    let user_agent = use_context::<Parts>()
        .and_then(|parts| {
            parts
                .headers
                .get(header::USER_AGENT)
                .and_then(|value| value.to_str().ok().map(str::to_owned))
        })
        .unwrap_or_default();
    let auth = auth();
    let registered = auth
        .finish_registration(&ceremony, &credential, &user_agent)
        .await
        .map_err(problem)?;
    let user_id = registered.user.id.0;
    if registered.new_account {
        info!(user_id, "nytt konto");
    }
    info!(
        user_id,
        passkey_id = registered.passkey_id.0,
        with_code = registered.with_code,
        "ny passkey"
    );
    if registered.with_code {
        let session = auth
            .create_session(&registered, cookie_token().as_deref())
            .await
            .map_err(problem)?;
        info!(user_id, "inloggning efter registrering");
        start_session(&session);
    }
    Ok(RegisteredView {
        passkey_name: registered.passkey_name,
        new_account: registered.new_account,
        with_code: registered.with_code,
    })
}

pub async fn start_login() -> Result<LoginStart, ServerFnError> {
    let started = auth().start_login().map_err(problem)?;
    Ok(LoginStart {
        ceremony: started.ceremony,
        challenge: started.challenge,
    })
}

pub async fn finish_login(
    ceremony: String,
    credential: PublicKeyCredential,
    persistent: bool,
    next: String,
) -> Result<String, ServerFnError> {
    match auth()
        .finish_login(
            &ceremony,
            &credential,
            persistent,
            cookie_token().as_deref(),
        )
        .await
    {
        Ok((logged_in, session)) => {
            info!(
                user_id = logged_in.user.id.0,
                passkey_id = logged_in.passkey_id.0,
                persistent,
                "inloggning"
            );
            start_session(&session);
            Ok(safe_next(&next))
        }
        // Kärnan loggar en varning med användarens id (krav P6).
        Err(AuthError::PossiblyCopied) => Err(Problem::PossiblyCopied.into_error()),
        // Kärnan loggar en okänd passkey och en nekad signatur med användarens id. Det som
        // återstår, till exempel en inloggning som har gått ut, har ingen känd användare.
        Err(other @ (AuthError::UnknownPasskey | AuthError::Ceremony(_))) => Err(problem(other)),
        Err(other) => {
            info!("misslyckad inloggning: {other}");
            Err(problem(other))
        }
    }
}

pub async fn account() -> Result<AccountView, ServerFnError> {
    let session = session_or_unauthorized()?;
    let passkeys = auth().passkeys(session.user.id).await.map_err(problem)?;
    Ok(AccountView {
        user: user_view(&session.user),
        created_at: time::to_minute(session.user.created_at),
        passkeys: passkeys
            .into_iter()
            .map(|passkey| PasskeyView {
                id: passkey.id.0,
                current: session.passkey_id == Some(passkey.id),
                name: passkey.name,
                created_at: time::to_minute(passkey.created_at),
                last_used_at: passkey.last_used_at.map(time::to_minute),
            })
            .collect(),
    })
}

pub async fn start_passkey() -> Result<RegistrationStart, ServerFnError> {
    let session = session_or_unauthorized()?;
    let started = auth()
        .start_session_passkey(session.user.id)
        .await
        .map_err(problem)?;
    Ok(RegistrationStart {
        ceremony: started.ceremony,
        challenge: started.challenge,
    })
}

pub async fn remove_passkey(id: i64) -> Result<RemovedView, ServerFnError> {
    let session = session_or_unauthorized()?;
    let removed = auth()
        .remove_passkey(&session, PasskeyId(id))
        .await
        .map_err(problem)?;
    info!(
        user_id = session.user.id.0,
        passkey_id = id,
        disconnected = removed.disconnected,
        "borttagen passkey"
    );
    Ok(RemovedView {
        name: removed.name,
        disconnected: removed.disconnected,
    })
}

pub async fn logout(next: Option<String>) -> Result<(), ServerFnError> {
    if let Some(token) = cookie_token() {
        auth().end_session(&token).await.map_err(problem)?;
    }
    if let Some(session) = current_session() {
        info!(user_id = session.user.id.0, "utloggning");
    }
    set_cookie(&removed_cookie(secure()));
    match next {
        Some(next) => {
            let next: String =
                url::form_urlencoded::byte_serialize(safe_next(&next).as_bytes()).collect();
            leptos_axum::redirect(&format!("/logga-in?next={next}"));
        }
        None => leptos_axum::redirect(LOGGED_OUT),
    }
    if let Some(response) = use_context::<ResponseOptions>() {
        response.set_status(StatusCode::SEE_OTHER);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_cookie_has_the_attributes() {
        let short = session_cookie("abc", false, false);
        assert_eq!(short, "maya_session=abc; HttpOnly; SameSite=Lax; Path=/");
        let long = session_cookie("abc", true, true);
        assert_eq!(
            long,
            "maya_session=abc; HttpOnly; SameSite=Lax; Path=/; Secure; Max-Age=2592000"
        );
    }
}
