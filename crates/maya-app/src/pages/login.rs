use leptos::{ev::SubmitEvent, prelude::*, task::spawn_local};
use leptos_meta::Title;
use leptos_router::hooks::{use_location, use_query_map};
use lucide_leptos::FingerprintPattern;

use super::common::{AuthLayout, hydrated, notice_view};
use crate::auth::{
    browser,
    ceremony::log_in,
    client::SIGNED_OUT,
    messages::{NO_JAVASCRIPT, Notice, UNSUPPORTED, WAITING},
    next_from_query,
};

/// `/logga-in` (krav W8, W9, W14, W15, W18 och W53).
#[component]
pub fn LoginPage() -> impl IntoView {
    let query = use_query_map();
    // `next` ur den råa queryn, eftersom `use_query_map` avkodar den två gånger (risk R7).
    let search = use_location().search;
    let ready = hydrated();
    let supported = RwSignal::new(true);
    let busy = RwSignal::new(false);
    let persistent = RwSignal::new(false);
    // Efter "Logga ut" i toppmenyn (krav I7).
    let notice = RwSignal::new(
        query
            .read_untracked()
            .get("utloggad")
            .map(|_| Notice::neutral("Du är utloggad.")),
    );
    Effect::new(move |_| {
        supported.set(browser::supported());
        if browser::take_notice(SIGNED_OUT).is_some() {
            notice.set(Some(Notice::neutral(
                "Du har loggats ut. Logga in igen för att fortsätta.",
            )));
        }
    });

    // Ett program har skickat hit användaren för att ge det tillgång (krav W53).
    let for_program = next_from_query(&search.get_untracked()).starts_with("/oauth/authorize");

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        notice.set(None);
        busy.set(true);
        let next = next_from_query(&search.get_untracked());
        let persistent = persistent.get_untracked();
        spawn_local(async move {
            match log_in(persistent, next).await {
                // Knappen står kvar som inaktiv tills nästa sida har laddats.
                Ok(path) => browser::go_to(&path),
                Err(failed) => {
                    notice.set(Some(failed));
                    busy.set(false);
                }
            }
        });
    };

    view! {
        <Title text="Logga in – Maya" />
        <AuthLayout>
            <section class="m-card m-card--form app-auth__card" aria-labelledby="login-heading">
                <form class="app-auth__form" on:submit=submit>
                    <div class="app-auth__intro">
                        <h1 class="m-heading-page" id="login-heading">
                            "Logga in"
                        </h1>
                        <div class="m-rule-double" aria-hidden="true"></div>
                        <p class="app-auth__lead">"Maya använder passkeys i stället för lösenord."</p>
                    </div>
                    {for_program
                        .then(|| {
                            view! {
                                <div class="m-notice" role="status">
                                    <span>
                                        "Ett program vill ansluta till Maya. Logga in för att se vilket och välja om det ska få tillgång."
                                    </span>
                                </div>
                            }
                        })}
                    <div class="m-field">
                        <label class="m-check">
                            <input
                                type="checkbox"
                                aria-describedby="persistent-hint"
                                prop:checked=move || persistent.get()
                                on:change=move |event| persistent.set(event_target_checked(&event))
                            />
                            "Håll mig inloggad på den här enheten"
                        </label>
                        <p class="m-field__hint app-auth__check-hint" id="persistent-hint">
                            "Annars loggas du ut när webbläsaren stängs, senast efter 12 timmar."
                        </p>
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
                    <button
                        class="m-button m-button--lg m-button--primary m-button--block"
                        type="submit"
                        disabled=move || !ready.get() || !supported.get() || busy.get()
                    >
                        <FingerprintPattern size=20 attr:aria-hidden="true" />
                        {move || if busy.get() { WAITING } else { "Logga in med passkey" }}
                    </button>
                </form>
            </section>
            <p class="app-auth__below">
                "Har du fått en engångskod? " <a href="/skapa-konto">"Använd den här"</a>
            </p>
        </AuthLayout>
    }
}
