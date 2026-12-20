//! Anropen till `navigator.credentials` i webbläsaren. Finns bara i WASM.

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use webauthn_rs_proto::{
    CreationChallengeResponse, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse,
};

/// Hur passkey-dialogen slutade, när den inte gav någon passkey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserError {
    /// Webbläsaren saknar WebAuthn.
    Unsupported,
    /// Användaren avbröt, eller dialogen stängdes av webbläsaren (`NotAllowedError`).
    Cancelled,
    /// Enheten har redan en av passkeysen i `excludeCredentials` (`InvalidStateError`).
    AlreadyRegistered,
    /// Övriga fel, med webbläsarens namn på felet.
    Other(String),
}

/// Om webbläsaren kan använda passkeys.
pub fn supported() -> bool {
    web_sys::window().is_some_and(|window| {
        js_sys::Reflect::get(&window, &"PublicKeyCredential".into())
            .is_ok_and(|value| !value.is_undefined())
    })
}

/// Öppnar dialogen för att skapa en passkey.
pub async fn create(
    challenge: CreationChallengeResponse,
) -> Result<RegisterPublicKeyCredential, BrowserError> {
    let options: web_sys::CredentialCreationOptions = challenge.into();
    let promise = credentials()?
        .create_with_options(&options)
        .map_err(error)?;
    Ok(credential(JsFuture::from(promise).await.map_err(error)?)?.into())
}

/// Öppnar dialogen för att logga in med en passkey.
pub async fn get(challenge: RequestChallengeResponse) -> Result<PublicKeyCredential, BrowserError> {
    let options: web_sys::CredentialRequestOptions = challenge.into();
    let promise = credentials()?.get_with_options(&options).map_err(error)?;
    Ok(credential(JsFuture::from(promise).await.map_err(error)?)?.into())
}

fn credentials() -> Result<web_sys::CredentialsContainer, BrowserError> {
    if !supported() {
        return Err(BrowserError::Unsupported);
    }
    let window = web_sys::window().ok_or(BrowserError::Unsupported)?;
    Ok(window.navigator().credentials())
}

fn credential(value: JsValue) -> Result<web_sys::PublicKeyCredential, BrowserError> {
    value
        .dyn_into()
        .map_err(|_| BrowserError::Other("ingen PublicKeyCredential".to_owned()))
}

fn error(value: JsValue) -> BrowserError {
    let name = value
        .dyn_ref::<web_sys::DomException>()
        .map(web_sys::DomException::name)
        .unwrap_or_default();
    match name.as_str() {
        // Webbläsaren skiljer inte på avbrutet och tidsgräns, av integritetsskäl.
        "NotAllowedError" | "AbortError" => BrowserError::Cancelled,
        "InvalidStateError" => BrowserError::AlreadyRegistered,
        "NotSupportedError" => BrowserError::Unsupported,
        _ => BrowserError::Other(name),
    }
}
