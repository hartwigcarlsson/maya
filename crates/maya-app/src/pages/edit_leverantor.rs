use leptos::prelude::*;
use leptos_meta::Title;
use lucide_leptos::ArrowLeft;

use super::{
    NotFoundPage,
    common::{NoticeView, leverantor_key, title_text},
    new_leverantor::{
        BetalningsvillkorFalt, Fel, Felsammanfattning, KontaktGrupp, LeverantorGrupp,
    },
};
use crate::{
    auth::messages::Notice,
    kontoplan::posted,
    leverantor::{EditLeverantorView, HANDELSE_FIELD, PostedLeverantor, edit_leverantor},
};

/// Sidan gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Sidan gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Leverantören gick inte att spara av ett annat skäl än fälten.
const FAILED: &str = "Leverantören gick inte att spara. Försök igen.";

/// `/foretag/<id>/leverantorer/<nummer>/andra` (krav W93 och W99).
#[component]
pub fn EditLeverantorSida() -> impl IntoView {
    let loaded = Resource::new(leverantor_key(), |(id, nummer)| async move {
        match nummer {
            Some(nummer) => edit_leverantor(id, nummer).await,
            None => Ok(None),
        }
    });
    let posted = SharedValue::new(posted::<PostedLeverantor>).into_inner();

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar formuläret …"</p> }>
            {move || {
                let posted = posted.clone();
                Suspend::new(async move {
                    match loaded.await {
                        Ok(Some(view)) => view! { <EditLeverantor view posted /> }.into_any(),
                        Ok(None) => view! { <NotFoundPage /> }.into_any(),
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
fn EditLeverantor(view: EditLeverantorView, posted: Option<PostedLeverantor>) -> impl IntoView {
    let sida = format!("/foretag/{}/leverantorer/{}", view.id, view.nummer);
    let title = title_text(format!(
        "Ändra leverantör {} {} – Maya",
        view.nummer, view.namn
    ));
    let posted = posted.unwrap_or_else(|| PostedLeverantor {
        falt: view.falt,
        ..PostedLeverantor::default()
    });
    let falt = posted.falt;
    let fel = Fel::new(posted.fel).med_markta(posted.samtidigt.as_ref());
    let busy = RwSignal::new(false);

    view! {
        <Title text=title />
        <a class="app-back app-break" href=sida.clone()>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            {view.namn.clone()}
        </a>
        <h1 class="m-heading-page">"Ändra leverantör"</h1>
        <p class="page-text app-kontoplan-meta app-break">
            {view.namn.clone()} " · leverantör " <span class="m-num">{view.nummer}</span>
        </p>
        <div class="m-rule-double" aria-hidden="true"></div>
        // Formuläret skickas som ett vanligt POST också med JavaScript (krav S36).
        <form
            class="app-leverantor-form"
            method="post"
            action=format!("{sida}/andra")
            novalidate
            on:submit=move |_| busy.set(true)
        >
            <input type="hidden" name=HANDELSE_FIELD value=falt.handelse.clone() />
            {posted
                .samtidigt
                .map(|samtidigt| {
                    view! { <NoticeView notice=Notice::danger(samtidigt.text) /> }
                })}
            <Felsammanfattning fel />
            <div class="m-form-groups">
                <LeverantorGrupp falt=falt.clone() lander=view.lander fel />
                <fieldset class="m-card m-fieldset">
                    <legend class="m-heading-card">"Betalning"</legend>
                    <BetalningsvillkorFalt value=falt.betalningsvillkor.clone() fel />
                    <p class="m-field__hint">"Betalkonton ändras på leverantörens sida."</p>
                </fieldset>
                <KontaktGrupp falt fel />
            </div>
            {posted.failed.then(|| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
            <div class="app-org-form__buttons">
                <button
                    class="m-button m-button--md m-button--primary"
                    type="submit"
                    disabled=move || busy.get()
                >
                    {move || if busy.get() { "Sparar …" } else { "Spara" }}
                </button>
                <a class="m-button m-button--md m-button--ghost" href=sida.clone()>
                    "Avbryt"
                </a>
            </div>
        </form>
    }
    .into_any()
}
