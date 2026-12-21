use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::hooks::use_params_map;

use super::NotFoundPage;
use crate::organisation::{OrganisationView, organisation};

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
                    Err(_) => {
                        view! {
                            <div class="m-notice m-notice--danger" role="alert">
                                <span>
                                    "Företaget gick inte att hämta. Ladda om sidan för att försöka igen."
                                </span>
                            </div>
                        }
                            .into_any()
                    }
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
    view! {
        <Title text=title />
        <a class="app-back" href="/foretag">
            "Alla företag"
        </a>
        <h1 class="m-heading-page" id="page-heading" tabindex="-1">
            {view.name.clone()}
        </h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        {notice
            .map(|text| {
                view! {
                    <div class="m-notice" role="status">
                        <span>{text}</span>
                    </div>
                }
            })}
        <section class="m-card" aria-labelledby="details-heading">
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
