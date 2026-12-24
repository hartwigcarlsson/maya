use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::hooks::use_params_map;
use lucide_leptos::ArrowLeft;

use super::{
    NotFoundPage,
    common::{FieldErrorText, NoticeView, redirect},
};
use crate::{
    auth::messages::Notice,
    kontoplan::{
        AVBRYT_FIELD, NAMN_FIELD, NUMMER_FIELD, NewKontoPage, NewKontoView, NummerFel,
        PostedNyttKonto, kontogrupp_text, new_konto, posted,
    },
};

/// Sidan gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Sidan gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Kontot gick inte att lägga till av ett annat skäl än fälten.
const FAILED: &str = "Kontot gick inte att lägga till. Försök igen.";

/// `/foretag/<id>/kontoplan/nytt-konto` (krav W75). Utan kontoplan leder sidan till "Skapa
/// kontoplan" (krav S29).
#[component]
pub fn NewKontoSida() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.read().get("id").unwrap_or_default();
    let loaded = Resource::new(id, new_konto);
    let posted = SharedValue::new(posted::<PostedNyttKonto>).into_inner();

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar kontoplanen …"</p> }>
            {move || {
                let posted = posted.clone();
                Suspend::new(async move {
                    match loaded.await {
                        Ok(NewKontoPage::Form(view)) => {
                            view! { <NewKonto view posted /> }.into_any()
                        }
                        Ok(NewKontoPage::NoKontoplan { id }) => {
                            redirect(&format!("/foretag/{id}/kontoplan/ny"));
                            ().into_any()
                        }
                        Ok(NewKontoPage::NotFound) => view! { <NotFoundPage /> }.into_any(),
                        Err(_) => {
                            view! { <NoticeView notice=Notice::danger(NOT_LOADED) /> }.into_any()
                        }
                    }
                })
            }}
        </Suspense>
    }
}

#[component]
fn NewKonto(view: NewKontoView, posted: Option<PostedNyttKonto>) -> impl IntoView {
    let base = format!("/foretag/{}/kontoplan", view.id);
    let posted = posted.unwrap_or_default();
    let first = posted
        .errors
        .nummer
        .is_some()
        .then_some(NUMMER_FIELD)
        .or_else(|| posted.errors.namn.is_some().then_some(NAMN_FIELD));
    let busy = RwSignal::new(false);
    let cancel = RwSignal::new(false);
    // Kontogruppen för numret, när fyra siffror är skrivna (krav J4 och W75).
    let grupp = RwSignal::new(kontogrupp_text(&view.kontogrupper, &posted.nummer));
    let kontogrupper = StoredValue::new(view.kontogrupper.clone());
    let nummer_error = posted.errors.nummer.clone();
    let namn_error = posted.errors.namn;
    let described = |hint: Option<&str>, error: Option<&str>| {
        let ids: Vec<&str> = hint.into_iter().chain(error).collect();
        (!ids.is_empty()).then(|| ids.join(" "))
    };

    view! {
        <Title text="Lägg till konto – Maya" />
        <a class="app-back" href=base.clone()>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            "Kontoplan"
        </a>
        <h1 class="m-heading-page">"Lägg till konto"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <section class="m-card app-org-card" aria-label="Kontot">
            // Formuläret skickas som ett vanligt POST också med JavaScript (krav S31).
            <form
                class="app-org-form"
                method="post"
                action=format!("{base}/nytt-konto")
                novalidate
                on:submit=move |_| {
                    if !cancel.get_untracked() {
                        busy.set(true);
                    }
                }
            >
                <div class="m-field">
                    <label class="m-label" for=NUMMER_FIELD>
                        "Kontonummer"
                    </label>
                    <input
                        class="m-input m-num app-konto-nummer"
                        id=NUMMER_FIELD
                        name=NUMMER_FIELD
                        type="text"
                        inputmode="numeric"
                        autocomplete="off"
                        aria-required="true"
                        autofocus=first == Some(NUMMER_FIELD) || first.is_none()
                        aria-invalid=nummer_error.is_some().to_string()
                        aria-describedby=described(
                            Some("nummer-hint"),
                            nummer_error.is_some().then_some("nummer-error"),
                        )
                        value=posted.nummer.clone()
                        on:input=move |event| {
                            let value = event_target_value(&event);
                            grupp.set(kontogrupper.with_value(|grupper| kontogrupp_text(grupper, &value)));
                        }
                    />
                    <p class="m-field__hint" id="nummer-hint">
                        "Fyra siffror, 1000–8999. Välj ett nummer i den kontogrupp som kontot hör till."
                    </p>
                    <p class="m-field__hint app-konto-grupp" id="kontogrupp" aria-live="polite">
                        {move || grupp.get()}
                    </p>
                    {nummer_error
                        .map(|error| {
                            let link = match &error {
                                NummerFel::ExistsInactive { nummer, .. } => {
                                    Some(format!("{base}/konto/{nummer}"))
                                }
                                _ => None,
                            };
                            view! {
                                <FieldErrorText id="nummer-error" text=error.text()>
                                    {link
                                        .map(|href| {
                                            view! {
                                                " "
                                                <a href=href>"Öppna kontot"</a>
                                            }
                                        })}
                                </FieldErrorText>
                            }
                        })}
                </div>
                <div class="m-field">
                    <label class="m-label" for=NAMN_FIELD>
                        "Namn"
                    </label>
                    <input
                        class="m-input"
                        id=NAMN_FIELD
                        name=NAMN_FIELD
                        type="text"
                        autocomplete="off"
                        aria-required="true"
                        autofocus=first == Some(NAMN_FIELD)
                        aria-invalid=namn_error.is_some().to_string()
                        aria-describedby=described(None, namn_error.is_some().then_some("namn-error"))
                        value=posted.namn.clone()
                    />
                    {namn_error
                        .map(|error| {
                            view! { <FieldErrorText id="namn-error" text=error.text().to_owned() /> }
                        })}
                </div>
                {posted.failed.then(|| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
                <div class="app-org-form__buttons">
                    <button
                        class="m-button m-button--md m-button--primary"
                        type="submit"
                        disabled=move || busy.get()
                    >
                        {move || if busy.get() { "Lägger till …" } else { "Lägg till konto" }}
                    </button>
                    <button
                        class="m-button m-button--md m-button--ghost"
                        type="submit"
                        name=AVBRYT_FIELD
                        value="1"
                        on:click=move |_| cancel.set(true)
                    >
                        "Avbryt"
                    </button>
                </div>
            </form>
        </section>
    }
}
