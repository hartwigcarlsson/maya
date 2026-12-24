//! Anropen till `navigator.credentials` i webbläsaren. Finns bara i WASM.

use crate::auth::messages::DialogError;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use webauthn_rs_proto::{
    CreationChallengeResponse, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse,
};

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
) -> Result<RegisterPublicKeyCredential, DialogError> {
    let options: web_sys::CredentialCreationOptions = challenge.into();
    let promise = credentials()?
        .create_with_options(&options)
        .map_err(error)?;
    Ok(credential(JsFuture::from(promise).await.map_err(error)?)?.into())
}

/// Öppnar dialogen för att logga in med en passkey.
pub async fn get(challenge: RequestChallengeResponse) -> Result<PublicKeyCredential, DialogError> {
    let options: web_sys::CredentialRequestOptions = challenge.into();
    let promise = credentials()?.get_with_options(&options).map_err(error)?;
    Ok(credential(JsFuture::from(promise).await.map_err(error)?)?.into())
}

fn credentials() -> Result<web_sys::CredentialsContainer, DialogError> {
    if !supported() {
        return Err(DialogError::Unsupported);
    }
    let window = web_sys::window().ok_or(DialogError::Unsupported)?;
    Ok(window.navigator().credentials())
}

fn credential(value: JsValue) -> Result<web_sys::PublicKeyCredential, DialogError> {
    value
        .dyn_into()
        .map_err(|_| DialogError::Other("ingen PublicKeyCredential".to_owned()))
}

fn error(value: JsValue) -> DialogError {
    let name = value
        .dyn_ref::<web_sys::DomException>()
        .map(web_sys::DomException::name)
        .unwrap_or_default();
    match name.as_str() {
        // Webbläsaren skiljer inte på avbrutet och tidsgräns, av integritetsskäl.
        "NotAllowedError" | "AbortError" => DialogError::Cancelled,
        "InvalidStateError" => DialogError::AlreadyRegistered,
        "NotSupportedError" => DialogError::Unsupported,
        _ => DialogError::Other(name),
    }
}

/// Den aktuella sökvägen med query, som `next`.
pub fn current_path() -> String {
    web_sys::window()
        .and_then(|window| {
            let location = window.location();
            Some(format!(
                "{}{}",
                location.pathname().ok()?,
                location.search().ok()?
            ))
        })
        .unwrap_or_else(|| "/".to_owned())
}

/// Laddar `path` på nytt från servern, så att den nya cookien följer med.
pub fn go_to(path: &str) {
    if let Some(window) = web_sys::window() {
        let _ = window.location().assign(path);
    }
}

/// Ett meddelande som nästa sida visar en gång. Sparas i `sessionStorage`, så att adressen
/// förblir ren.
pub fn leave_notice(key: &str, text: &str) {
    if let Some(storage) = session_storage() {
        let _ = storage.set_item(key, text);
    }
}

/// Meddelandet som förra sidan lämnade, om det finns. Tas bort när det läses.
pub fn take_notice(key: &str) -> Option<String> {
    let storage = session_storage()?;
    let text = storage.get_item(key).ok().flatten()?;
    let _ = storage.remove_item(key);
    Some(text)
}

fn session_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok().flatten()
}

/// Koden efter `#` i adressen. Tas bort ur adressfältet när den läses (krav W10).
pub fn take_hash() -> Option<String> {
    let window = web_sys::window()?;
    let hash = window.location().hash().ok()?;
    let code = hash.strip_prefix('#')?.trim().to_owned();
    if code.is_empty() {
        return None;
    }
    let path = window.location().pathname().ok()?;
    let _ = window
        .history()
        .ok()?
        .replace_state_with_url(&JsValue::NULL, "", Some(&path));
    Some(code)
}

/// Flyttar fokus till elementet med `id`.
pub fn focus(id: &str) {
    let element = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(id))
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(element) = element {
        let _ = element.focus();
    }
}

/// Ger fokus åt det första elementet i `ids` som kan ta emot det. En inaktiv knapp eller ett
/// element som inte finns hoppas över.
pub fn focus_first(ids: &[&str]) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    for id in ids {
        focus(id);
        if document
            .active_element()
            .is_some_and(|element| element.id() == *id)
        {
            return;
        }
    }
}

/// Om sidan har ett element med `id`.
pub fn exists(id: &str) -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(id))
        .is_some()
}

/// Sätter `data-hydrated` på `<html>` när sidan har tagits över i webbläsaren.
pub fn mark_hydrated() {
    if let Some(root) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
    {
        let _ = root.set_attribute("data-hydrated", "");
    }
}
