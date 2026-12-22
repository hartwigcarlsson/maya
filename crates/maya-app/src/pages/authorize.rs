use leptos::{ev::MouseEvent, prelude::*, task::spawn_local};
use leptos_meta::Title;
use leptos_router::hooks::use_location;
use lucide_leptos::FingerprintPattern;

use super::common::{AuthLayout, NoticeView, hydrated, notice_view};
use crate::{
    auth::{
        browser,
        messages::{NO_JAVASCRIPT, Notice, UNSUPPORTED, WAITING},
    },
    oauth::{AuthorizeView, GrantView, authorize_request, give_access},
};

/// Sidan gick inte att hämta. Händer bara om servern inte svarar.
const NOT_LOADED: &str = "Begäran gick inte att kontrollera. Ladda om sidan för att försöka igen.";

/// `/oauth/authorize` (krav O5–O9 och W42–W46). Grinden har redan krävt en session (O5).
#[component]
pub fn AuthorizePage() -> impl IntoView {
    // Den råa queryn, eftersom leptos_router avkodar värdena två gånger (risk R7).
    let search = use_location().search;
    let page = OnceResource::new(authorize_request(search.get_untracked()));

    view! {
        <Suspense>
            {move || Suspend::new(async move {
                match page.await {
                    Ok(AuthorizeView::Ready(view)) => {
                        view! { <GrantCard view query=search.get_untracked() /> }.into_any()
                    }
                    Ok(AuthorizeView::Invalid) => view! { <InvalidRequest /> }.into_any(),
                    Ok(AuthorizeView::Redirect(location)) => {
                        redirect(&location);
                        ().into_any()
                    }
                    Err(_) => {
                        view! {
                            <AuthLayout>
                                <NoticeView notice=Notice::danger(NOT_LOADED) />
                            </AuthLayout>
                        }
                            .into_any()
                    }
                }
            })}
        </Suspense>
    }
}

/// Skickar webbläsaren till klienten med felet (O7): på servern med `303`, och i webbläsaren
/// om sidan nåddes utan att laddas om.
fn redirect(location: &str) {
    #[cfg(feature = "ssr")]
    if let Some(response) = use_context::<leptos_axum::ResponseOptions>() {
        response.set_status(http::StatusCode::SEE_OTHER);
        if let Ok(value) = http::HeaderValue::from_str(location) {
            response.insert_header(http::header::LOCATION, value);
        }
    }
    browser::go_to(location);
}

/// Sidan "Ge tillgång" (krav W42–W46, W51 och W55).
#[component]
fn GrantCard(view: GrantView, query: String) -> impl IntoView {
    let ready = hydrated();
    let supported = RwSignal::new(true);
    let busy = RwSignal::new(false);
    let notice = RwSignal::new(None::<Notice>);
    Effect::new(move |_| supported.set(browser::supported()));

    let email = view.user.email.clone();
    let give = move |event: MouseEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        notice.set(None);
        busy.set(true);
        let query = query.clone();
        let email = email.clone();
        spawn_local(async move {
            match give_access(query, &email).await {
                // Knapparna står kvar som inaktiva tills webbläsaren har lämnat sidan.
                Ok(location) => browser::go_to(&location),
                Err(failed) => {
                    notice.set(Some(failed));
                    busy.set(false);
                }
            }
        });
    };

    let heading = match view.client_name.as_deref() {
        Some(name) if name.chars().count() <= 40 => format!("Ge {name} tillgång till Maya?"),
        _ => "Ge ett program tillgång till Maya?".to_owned(),
    };
    let recipient = if view.loopback {
        "Den här datorn (localhost)".to_owned()
    } else {
        view.redirect_host.clone()
    };
    let warning = if view.loopback {
        "Programmet körs på den här datorn. Ge bara tillgång om du själv just bad det ansluta till Maya."
            .to_owned()
    } else {
        format!(
            "Programmet tar emot svaret på {}. Ge bara tillgång om du känner igen adressen och själv just bad programmet ansluta till Maya.",
            view.redirect_host
        )
    };

    view! {
        <Title text="Ge tillgång – Maya" />
        <AuthLayout>
            <section class="m-card m-card--form app-auth__card" aria-labelledby="grant-heading">
                <div class="app-auth__form">
                    <div class="app-auth__intro">
                        <h1 class="m-heading-page app-break" id="grant-heading">
                            {heading}
                        </h1>
                        <div class="m-rule-double" aria-hidden="true"></div>
                        <p class="app-auth__lead">
                            "Programmet kan läsa alla dina företag i Maya, även dem du registrerar senare, och Mayas systemstatus. Det kan inte ändra något. Det programmet läser lämnar Maya och kan skickas till AI-tjänsten som programmet använder."
                        </p>
                    </div>
                    <dl class="app-auth__user">
                        <div>
                            <dt>"Inloggad som"</dt>
                            <dd class="app-grant__user">
                                <span class="app-break">
                                    {view.user.name.clone()}
                                    <br />
                                    {view.user.email.clone()}
                                </span>
                                // "Byt konto" loggar ut och leder tillbaka hit efter inloggningen (W52).
                                <form class="app-grant__switch" method="post" action="/api/logout">
                                    <input type="hidden" name="next" value=view.next.clone() />
                                    <button
                                        class="m-button m-button--ghost"
                                        type="submit"
                                        disabled=move || busy.get()
                                    >
                                        "Byt konto"
                                    </button>
                                </form>
                            </dd>
                        </div>
                        <div>
                            <dt>"Program"</dt>
                            {match view.client_name {
                                Some(name) => {
                                    view! {
                                        <dd class="app-break">{name}</dd>
                                        <dd class="m-field__hint">
                                            "Namnet anges av programmet självt."
                                        </dd>
                                    }
                                        .into_any()
                                }
                                None => {
                                    view! { <dd>"Programmet har inte uppgett något namn."</dd> }
                                        .into_any()
                                }
                            }}
                        </div>
                        <div>
                            <dt>"Svaret skickas till"</dt>
                            <dd class="app-break">{recipient}</dd>
                        </div>
                    </dl>
                    <div class="m-notice" role="note">
                        <span class="app-break">{warning}</span>
                    </div>
                    <Show when=move || !ready.get()>
                        <div class="m-notice" role="status">
                            <span>{NO_JAVASCRIPT}</span>
                        </div>
                    </Show>
                    <Show when=move || ready.get() && !supported.get()>
                        <div class="m-notice m-notice--danger" role="alert">
                            <span>{UNSUPPORTED}</span>
                        </div>
                    </Show>
                    {notice_view(notice)}
                    <div class="app-grant__buttons">
                    <button
                        class="m-button m-button--lg m-button--primary m-button--block"
                        type="button"
                        disabled=move || !ready.get() || !supported.get() || busy.get()
                        on:click=give
                    >
                        <FingerprintPattern size=20 attr:aria-hidden="true" />
                        {move || if busy.get() { WAITING } else { "Ge tillgång med passkey" }}
                    </button>
                    // Ett vanligt formulär, så att "Avbryt" fungerar utan JavaScript (O19).
                    <form class="app-grant__cancel" method="post" action="/oauth/authorize">
                        {view
                            .fields
                            .into_iter()
                            .map(|(name, value)| {
                                view! { <input type="hidden" name=name value=value /> }
                            })
                            .collect_view()}
                        <button
                            class="m-button m-button--md m-button--ghost m-button--block"
                            type="submit"
                            disabled=move || busy.get()
                        >
                            "Avbryt"
                        </button>
                    </form>
                    </div>
                    <p class="m-field__hint">
                        "Tillgången gäller tills du kopplar från programmet på sidan Konto, eller efter 30 dagar utan användning."
                    </p>
                </div>
            </section>
        </AuthLayout>
    }
}

/// Felsidan i O6 och W45, med statuskoden 400. Leder aldrig vidare.
#[component]
pub fn InvalidRequest() -> impl IntoView {
    #[cfg(feature = "ssr")]
    if let Some(response) = use_context::<leptos_axum::ResponseOptions>() {
        response.set_status(http::StatusCode::BAD_REQUEST);
    }

    view! {
        <Title text="Anslutningen kan inte fortsätta – Maya" />
        <AuthLayout>
            <section class="m-card m-card--form app-auth__card" aria-labelledby="invalid-heading">
                <div class="app-auth__form">
                    <div class="app-auth__intro">
                        <h1 class="m-heading-page" id="invalid-heading">
                            "Anslutningen kan inte fortsätta"
                        </h1>
                        <div class="m-rule-double" aria-hidden="true"></div>
                        <p class="app-auth__lead">
                            "Programmet som skickade dig hit är inte registrerat i Maya, eller adressen det vill ha svaret till stämmer inte. Inget program har fått tillgång. Starta anslutningen på nytt från programmet."
                        </p>
                    </div>
                    <a class="m-button m-button--md m-button--secondary m-button--block" href="/">
                        "Till Maya"
                    </a>
                </div>
            </section>
        </AuthLayout>
    }
}
