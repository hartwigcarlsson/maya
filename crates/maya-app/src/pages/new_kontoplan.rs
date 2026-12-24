use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::hooks::use_params_map;
use lucide_leptos::{ArrowLeft, ExternalLink};

use super::{
    NotFoundPage,
    common::{NoticeView, redirect},
};
use crate::{
    auth::messages::Notice,
    kontoplan::{NewKontoplanPage, NewKontoplanView, PostedKontoplan, new_kontoplan, posted},
};

/// Sidan gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Sidan gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Kontoplanen gick inte att skapa av ett annat skäl än att den redan finns.
const FAILED: &str = "Kontoplanen gick inte att skapa. Försök igen.";

/// `/foretag/<id>/kontoplan/ny` (krav W71). Ett företag med kontoplan leder till kontoplanen,
/// och ett som inte finns eller inte är användarens ger sidan för en okänd sökväg (krav S29).
#[component]
pub fn NewKontoplanPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.read().get("id").unwrap_or_default();
    let loaded = Resource::new(id, new_kontoplan);
    let posted = SharedValue::new(posted::<PostedKontoplan>).into_inner();

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar företaget …"</p> }>
            {move || {
                let posted = posted.clone();
                Suspend::new(async move {
                    match loaded.await {
                        Ok(NewKontoplanPage::Form(view)) => {
                            view! { <NewKontoplan view posted /> }.into_any()
                        }
                        Ok(NewKontoplanPage::HasKontoplan { id }) => {
                            redirect(&format!("/foretag/{id}/kontoplan"));
                            ().into_any()
                        }
                        Ok(NewKontoplanPage::NotFound) => view! { <NotFoundPage /> }.into_any(),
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
fn NewKontoplan(view: NewKontoplanView, posted: Option<PostedKontoplan>) -> impl IntoView {
    let back = format!("/foretag/{}", view.id);
    let action = format!("/foretag/{}/kontoplan/ny", view.id);
    let failed = posted.is_some_and(|posted| posted.failed);
    // Formuläret skickas som ett vanligt POST också med JavaScript. Knappen säger vad som
    // pågår tills nästa sida kommer (krav W71).
    let busy = RwSignal::new(false);
    let antal = view.konton.len();

    view! {
        <Title text="Skapa kontoplan – Maya" />
        <a class="app-back app-break" href=back.clone()>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            {view.name.clone()}
        </a>
        <h1 class="m-heading-page">"Skapa kontoplan"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <p class="page-text app-kontoplan-lead">
            "Maya skapar kontoplanen från ett urval av 130 konton ur BAS-kontoplanen 2026, de som ett litet aktiebolag brukar behöva. Konton som saknas lägger du till själv, eller låter en AI-klient föreslå."
        </p>
        <details class="app-kontoplan-urval">
            <summary>{format!("Visa de {antal} kontona")}</summary>
            <div class="m-card m-card--flush app-kontoplan-urval__card">
                <table class="m-table m-table--stack app-urval-table">
                    <thead>
                        <tr>
                            <th scope="col" style="width: 14%">"Konto"</th>
                            <th scope="col" style="width: 50%">"Namn"</th>
                            <th scope="col" style="width: 36%">"Kontogrupp"</th>
                        </tr>
                    </thead>
                    <tbody>
                        {view
                            .konton
                            .iter()
                            .map(|(nummer, namn, grupp)| {
                                view! {
                                    <tr>
                                        <th scope="row" class="m-num">{*nummer}</th>
                                        <td class="m-table__wrap">{namn.clone()}</td>
                                        <td class="m-table__wrap">{grupp.clone()}</td>
                                    </tr>
                                }
                            })
                            .collect_view()}
                    </tbody>
                </table>
            </div>
            <p class="page-text">
                <a
                    class="app-external"
                    href="https://www.bas.se/kontoplaner/"
                    target="_blank"
                    rel="noopener"
                >
                    "BAS-kontoplanen på bas.se (öppnas i ny flik)"
                    <ExternalLink size=16 attr:aria-hidden="true" />
                </a>
            </p>
        </details>
        <section class="m-card app-org-card" aria-label="Kontoplanen">
            <form
                class="app-org-form"
                method="post"
                action=action
                on:submit=move |_| busy.set(true)
            >
                {view
                    .eget_kapital
                    .clone()
                    .map(|text| view! { <NoticeView notice=Notice::neutral(text) /> })}
                <p class="m-field__hint">
                    "Alla konton läggs in som aktiva. Sedan kan du lägga till konton, byta namn, inaktivera och ta bort dem, eller låta en AI-klient föreslå ändringar. Själva kontoplanen går inte att ta bort eller byta ut i den här versionen av Maya."
                </p>
                {failed.then(|| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
                <div class="app-org-form__buttons">
                    <button
                        class="m-button m-button--md m-button--primary"
                        type="submit"
                        disabled=move || busy.get()
                    >
                        {move || if busy.get() { "Skapar …" } else { "Skapa kontoplan" }}
                    </button>
                    <a class="m-button m-button--md m-button--ghost" href=back>
                        "Avbryt"
                    </a>
                </div>
            </form>
        </section>
    }
}
