use leptos::prelude::*;
use leptos_meta::Title;
use lucide_leptos::ArrowLeft;

use super::{
    NotFoundPage,
    common::{NoticeView, leverantor_key, title_text},
};
use crate::{
    auth::messages::Notice,
    kontoplan::posted,
    leverantor::{PostedHandling, RemoveLeverantorView, remove_leverantor},
};

/// Sidan gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Sidan gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Orsaken står i serverns logg.
const FAILED: &str = "Leverantören gick inte att ta bort. Försök igen.";

/// `/foretag/<id>/leverantorer/<nummer>/ta-bort` (krav W95): en sida i stället för en dialog, så
/// att borttagningen fungerar utan JavaScript.
#[component]
pub fn RemoveLeverantorSida() -> impl IntoView {
    let loaded = Resource::new(leverantor_key(), |(id, nummer)| async move {
        match nummer {
            Some(nummer) => remove_leverantor(id, nummer).await,
            None => Ok(None),
        }
    });
    let posted = SharedValue::new(posted::<PostedHandling>).into_inner();

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar leverantören …"</p> }>
            {move || {
                Suspend::new(async move {
                    match loaded.await {
                        Ok(Some(view)) => view! { <RemoveLeverantor view posted /> }.into_any(),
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
fn RemoveLeverantor(view: RemoveLeverantorView, posted: Option<PostedHandling>) -> impl IntoView {
    let sida = format!("/foretag/{}/leverantorer/{}", view.id, view.nummer);
    let rubrik = format!("Ta bort {}?", view.namn);
    let busy = RwSignal::new(false);

    view! {
        <Title text=title_text(format!("{rubrik} – Maya")) />
        <a class="app-back app-break" href=sida.clone()>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            {view.namn}
        </a>
        <h1 class="m-heading-page app-break">{rubrik}</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <section class="m-card app-org-card app-leverantor-card" aria-label="Bekräfta">
            <p class="page-text">
                {format!(
                    "Uppgifterna och historiken raderas och går inte att få tillbaka. Kvar blir att leverantör {} fanns och togs bort av dig.",
                    view.nummer,
                )}
            </p>
            " "
            <p class="page-text">
                "Vill du bara slippa se leverantören räcker det att inaktivera den."
            </p>
            {posted.filter(|posted| posted.failed).map(|_| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
            <form
                class="app-org-form__buttons app-leverantor-confirm"
                method="post"
                action=format!("{sida}/ta-bort")
                on:submit=move |_| busy.set(true)
            >
                <a class="m-button m-button--md m-button--secondary" href=sida.clone()>
                    "Avbryt"
                </a>
                <button
                    class="m-button m-button--md m-button--primary"
                    type="submit"
                    disabled=move || busy.get()
                >
                    {move || if busy.get() { "Tar bort …" } else { "Ta bort leverantör" }}
                </button>
            </form>
        </section>
    }
    .into_any()
}
