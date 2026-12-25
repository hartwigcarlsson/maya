use leptos::prelude::*;
use leptos_meta::Title;
use lucide_leptos::ArrowLeft;

use super::{
    NotFoundPage,
    common::{NoticeView, leverantor_key},
    new_leverantor::{BetalkontoFalt, Fel, Felsammanfattning},
};
use crate::{
    auth::messages::Notice,
    kontoplan::posted,
    leverantor::{FORVALT_FIELD, NewBetalkontoView, PostedLeverantor, new_betalkonto},
};

/// Sidan gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Sidan gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Betalkontot gick inte att lägga till av ett annat skäl än fälten.
const FAILED: &str = "Betalkontot gick inte att lägga till. Försök igen.";

/// `/foretag/<id>/leverantorer/<nummer>/betalkonto` (krav W105 och W106).
#[component]
pub fn NewBetalkontoSida() -> impl IntoView {
    let loaded = Resource::new(leverantor_key(), |(id, nummer)| async move {
        match nummer {
            Some(nummer) => new_betalkonto(id, nummer).await,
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
                        Ok(Some(view)) => view! { <NewBetalkonto view posted /> }.into_any(),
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
fn NewBetalkonto(view: NewBetalkontoView, posted: Option<PostedLeverantor>) -> impl IntoView {
    let sida = format!("/foretag/{}/leverantorer/{}", view.id, view.nummer);
    let posted = posted.unwrap_or_default();
    let fel = Fel::new(posted.fel).med_forst("sort");
    let forvalt = posted.falt.forvalt == "1";
    let busy = RwSignal::new(false);

    view! {
        <Title text="Lägg till betalkonto – Maya" />
        <a class="app-back app-break" href=sida.clone()>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            {view.namn}
        </a>
        <h1 class="m-heading-page">"Lägg till betalkonto"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <section class="m-card app-org-card" aria-label="Betalkontot">
            <form
                class="app-org-form"
                method="post"
                action=format!("{sida}/betalkonto")
                novalidate
                on:submit=move |_| busy.set(true)
            >
                <Felsammanfattning fel />
                <BetalkontoFalt falt=posted.falt fel valfritt=false />
                // Det första betalkontot blir förvalt av sig självt (krav V23).
                {view
                    .har_konton
                    .then(|| {
                        view! {
                            <label class="m-check">
                                <input
                                    type="checkbox"
                                    id=FORVALT_FIELD
                                    name=FORVALT_FIELD
                                    value="1"
                                    checked=forvalt
                                />
                                "Gör till förvalt"
                            </label>
                        }
                    })}
                {posted.failed.then(|| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
                <div class="app-org-form__buttons">
                    <button
                        class="m-button m-button--md m-button--primary"
                        type="submit"
                        disabled=move || busy.get()
                    >
                        {move || if busy.get() { "Lägger till …" } else { "Lägg till betalkonto" }}
                    </button>
                    <a class="m-button m-button--md m-button--ghost" href=sida.clone()>
                        "Avbryt"
                    </a>
                </div>
            </form>
        </section>
    }
    .into_any()
}
