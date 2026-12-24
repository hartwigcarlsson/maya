//! Delar som flera sidor använder.

use leptos::prelude::*;
use lucide_leptos::CircleAlert;

use crate::auth::messages::Notice;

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
    id: &'static str,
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
