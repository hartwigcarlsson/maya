//! Delar som flera sidor använder.

use leptos::{prelude::*, wasm_bindgen::JsCast, web_sys};
use leptos_router::hooks::use_params_map;
use lucide_leptos::{Check, CircleAlert};

use crate::{auth::messages::Notice, kontoplan::BeslutStatus, leverantor::parse_nummer};

/// Ett meddelande, `.m-notice` eller `.m-notice--danger` med ikonen `circle-alert`.
#[component]
pub fn NoticeView(notice: Notice) -> impl IntoView {
    if notice.danger {
        view! {
            <div class="m-notice m-notice--danger" role="alert">
                <CircleAlert size=18 attr:aria-hidden="true" />
                <span>{notice.text}</span>
            </div>
        }
        .into_any()
    } else {
        view! {
            <div class="m-notice" role="status">
                <span>{notice.text}</span>
            </div>
        }
        .into_any()
    }
}

/// Meddelandet i `notice`, om det finns något.
pub fn notice_view(notice: RwSignal<Option<Notice>>) -> impl IntoView {
    move || notice.get().map(|notice| view! { <NoticeView notice /> })
}

/// Statusen för ett beslutat förslag (krav W78 i spec 006 och W104 i spec 007).
#[component]
pub fn StatusChip(status: BeslutStatus) -> impl IntoView {
    match status {
        BeslutStatus::Godkant => view! {
            <span class="m-chip m-chip--success">
                <Check size=12 attr:aria-hidden="true" />
                "Godkänt"
            </span>
        }
        .into_any(),
        BeslutStatus::Avvisat => view! { <span class="m-chip">"Avvisat"</span> }.into_any(),
        BeslutStatus::Angrat => view! { <span class="m-chip">"Ångrat"</span> }.into_any(),
    }
}

/// Layouten för `/logga-in` och `/skapa-konto`: kortet centrerat på bokföringslinjer.
#[component]
pub fn AuthLayout(children: Children) -> impl IntoView {
    view! {
        <div class="app-auth m-ledger-lines">
            <div class="app-auth__column">{children()}</div>
        </div>
    }
}

/// Blir `true` när sidan är hydrerad. Knappar för passkeys renderas inaktiva från servern (krav W14).
pub fn hydrated() -> RwSignal<bool> {
    let ready = RwSignal::new(false);
    // Effekter körs bara i webbläsaren.
    Effect::new(move |_| ready.set(true));
    ready
}

/// Felet under ett fält, med `id` som fältets `aria-describedby` pekar på.
#[component]
pub fn FieldError(id: &'static str, text: &'static str) -> impl IntoView {
    view! {
        <p class="m-field__error" id=id>
            <CircleAlert size=16 attr:aria-hidden="true" />
            {text}
        </p>
    }
}

/// Till `location`: på servern med `303`, och i webbläsaren efter ett sidbyte (krav S24 och
/// S29).
pub fn redirect(location: &str) {
    #[cfg(feature = "ssr")]
    if let Some(response) = use_context::<leptos_axum::ResponseOptions>() {
        response.set_status(http::StatusCode::SEE_OTHER);
        if let Ok(value) = http::HeaderValue::from_str(location) {
            response.insert_header(http::header::LOCATION, value);
        }
    }
    crate::auth::browser::go_to(location);
}

/// Felet under ett fält med text som räknas ut, och det som ska stå efter texten, till exempel
/// en länk.
#[component]
pub fn FieldErrorText(
    #[prop(into)] id: String,
    text: String,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    view! {
        <p class="m-field__error" id=id>
            <CircleAlert size=16 attr:aria-hidden="true" />
            <span>{text} {children.map(|children| children())}</span>
        </p>
    }
}

/// Text som ska stå i ett element vars innehåll Leptos skriver utan escaping på servern.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

/// Sidans titel, när den har ett namn i sig. `leptos_meta` skriver texten rakt i `<title>` på
/// servern, så där escapas den. I webbläsaren sätts titeln som text.
pub fn title_text(text: String) -> String {
    if cfg!(feature = "ssr") {
        escape(&text)
    } else {
        text
    }
}

/// Innehållet i en `<textarea>`, för `inner_html` (krav W101). Leptos escapar inte det som står i
/// en `<textarea>`, och `prop:value` skrivs inte ut av servern. När sidan läses tar webbläsaren
/// bort en radbrytning först i fältet, så servern lägger till en. När fältet skapas i webbläsaren
/// tas den inte bort. Radbrytningar som ett formulär skickade som CR LF blir LF.
pub fn textarea_html(text: &str) -> String {
    let start = if cfg!(feature = "ssr") { "\n" } else { "" };
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    format!("{start}{}", escape(&text))
}

/// Företagets id och leverantörsnumret i adressen, för leverantörens sidor. `None` för ett nummer
/// som inte är ett tal.
pub fn leverantor_key() -> impl Fn() -> (String, Option<i64>) + Send + Sync + 'static {
    let params = use_params_map();
    move || {
        let params = params.read();
        (
            params.get("id").unwrap_or_default(),
            params.get("nummer").as_deref().and_then(parse_nummer),
        )
    }
}

/// Fältet med namnet `name` i ett formulär i webbläsaren.
pub fn input_in(form: &web_sys::HtmlFormElement, name: &str) -> Option<web_sys::HtmlInputElement> {
    form.query_selector(&format!("[name={name}]"))
        .ok()
        .flatten()
        .and_then(|element| element.dyn_into().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Titeln och adressen kan inte bli HTML (krav G16 och W101).
    #[test]
    fn text_is_escaped() {
        assert_eq!(
            escape("</title><b> & &lt;"),
            "&lt;/title>&lt;b> &amp; &amp;lt;"
        );
        if cfg!(feature = "ssr") {
            assert_eq!(title_text("A & B".to_owned()), "A &amp; B");
            assert_eq!(textarea_html("\r\n</textarea>"), "\n\n&lt;/textarea>");
        } else {
            assert_eq!(title_text("A & B".to_owned()), "A & B");
            assert_eq!(textarea_html("\r\n</textarea>"), "\n&lt;/textarea>");
        }
    }
}
