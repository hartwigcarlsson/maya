use leptos::{html::H1, prelude::*};
use leptos_meta::Title;
use leptos_router::hooks::use_params_map;
use lucide_leptos::ArrowLeft;

use super::{NotFoundPage, common::NoticeView};
use crate::{
    auth::messages::Notice,
    organisation::{OrganisationView, organisation},
};

/// Företaget gick inte att hämta vid sidbyte (krav W40).
const NOT_LOADED: &str = "Företaget gick inte att hämta. Ladda om sidan för att försöka igen.";

/// `/foretag/<id>` (krav W35 och W36). Ett företag som inte finns eller inte är användarens
/// ger sidan för en okänd sökväg (krav S17).
#[component]
pub fn OrganisationPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.read().get("id").unwrap_or_default();
    let loaded = Resource::new(id, organisation);

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar företaget …"</p> }>
            {move || Suspend::new(async move {
                match loaded.await {
                    Ok(Some(view)) => view! { <Details view /> }.into_any(),
                    Ok(None) => view! { <NotFoundPage /> }.into_any(),
                    Err(_) => view! { <NoticeView notice=Notice::danger(NOT_LOADED) /> }.into_any(),
                }
            })}
        </Suspense>
    }
}

#[component]
fn Details(view: OrganisationView) -> impl IntoView {
    let title = format!("{} – Maya", view.name);
    let notice = view
        .just_registered
        .then(|| format!("{} är registrerat i Maya.", view.name));
    // Efter registreringen får rubriken fokus, så att en skärmläsare läser namnet och beskedet
    // (krav W35). Efter ett sidbyte skapas rubriken inuti Suspense innan den sätts in i sidan,
    // och fokus på ett element utanför sidan gör ingenting. Därför väntar effekten en frame.
    // Effekter körs bara i webbläsaren.
    let heading = NodeRef::<H1>::new();
    if view.just_registered {
        Effect::new(move |_| {
            if let Some(heading) = heading.get() {
                request_animation_frame(move || {
                    let _ = heading.focus();
                });
            }
        });
    }
    view! {
        <Title text=title />
        <a class="app-back" href="/foretag">
            <ArrowLeft size=16 attr:aria-hidden="true" />
            "Alla företag"
        </a>
        <h1 class="m-heading-page app-break" id="page-heading" tabindex="-1" node_ref=heading>
            {view.name.clone()}
        </h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        {notice
            .map(|text| {
                view! {
                    <div class="m-notice app-break" role="status">
                        <span>{text}</span>
                    </div>
                }
            })}
        <section class="m-card app-org-details" aria-labelledby="details-heading">
            <h2 class="m-heading-card" id="details-heading">
                "Företagsuppgifter"
            </h2>
            <dl class="app-values">
                <div>
                    <dt>"Organisationsnummer"</dt>
                    <dd class="m-num">{view.organisationsnummer}</dd>
                </div>
                <div>
                    <dt>"Namn"</dt>
                    <dd>{view.name}</dd>
                </div>
                <div>
                    <dt>"Registrerat i Maya"</dt>
                    <dd class="m-num">{view.registered_at}</dd>
                </div>
                <div>
                    <dt>"Registrerat av"</dt>
                    <dd>{view.registered_by}</dd>
                </div>
            </dl>
        </section>
        <p class="page-text">
            "Det finns inget mer att göra för företaget än. Räkenskapsår, kontoplan och bokföring kommer i senare versioner av Maya."
        </p>
    }
}
