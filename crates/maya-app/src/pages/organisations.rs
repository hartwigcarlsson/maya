use leptos::prelude::*;
use leptos_meta::Title;
use lucide_leptos::Plus;

use super::{
    common::NoticeView,
    new_organisation::{RegistrationForm, posted},
};
use crate::{
    auth::messages::Notice,
    organisation::{OrganisationRow, PostedForm, organisations},
};

/// Företagen gick inte att hämta vid sidbyte (krav W40).
const NOT_LOADED: &str = "Företagen gick inte att hämta. Ladda om sidan för att försöka igen.";

/// `/foretag`: användarens företag, eller välkomstläget när hen inte har några (krav W26–W28).
#[component]
pub fn OrganisationsPage() -> impl IntoView {
    // Ett POST till /foretag med fel visar alltid välkomstlägets formulär, även om fliken
    // öppnades innan användaren hade något företag.
    let posted = posted();
    let loaded = Resource::new(|| (), |()| organisations());

    view! {
        <Title text="Företag – Maya" />
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar företagen …"</p> }>
            {move || {
                let posted = posted.clone();
                Suspend::new(async move {
                    match loaded.await {
                        Ok(_) if posted.is_some() => view! { <Welcome posted /> }.into_any(),
                        Ok(list) if list.is_empty() => view! { <Welcome posted /> }.into_any(),
                        Ok(list) => view! { <List list /> }.into_any(),
                        Err(_) => {
                            view! { <NoticeView notice=Notice::danger(NOT_LOADED) /> }.into_any()
                        }
                    }
                })
            }}
        </Suspense>
    }
}

/// Välkomstläget: formuläret direkt, på bokföringslinjer (krav W28).
#[component]
fn Welcome(posted: Option<PostedForm>) -> impl IntoView {
    view! {
        <div class="app-auth m-ledger-lines">
            <div class="app-auth__column">
                <section class="m-card m-card--form app-auth__card" aria-labelledby="welcome-heading">
                    <div class="app-auth__form">
                        <div class="app-auth__intro">
                            <h1 class="m-heading-page" id="welcome-heading">
                                "Ditt första företag"
                            </h1>
                            <div class="m-rule-double" aria-hidden="true"></div>
                            <p class="app-auth__lead">
                                "Registrera det företag eller den förening du sköter ekonomin för. Fler lägger du till senare."
                            </p>
                        </div>
                        <RegistrationForm action="/foretag" welcome=true posted />
                    </div>
                </section>
            </div>
        </div>
    }
}

/// Rubriken och tabellen (krav W26 och W27).
#[component]
fn List(list: Vec<OrganisationRow>) -> impl IntoView {
    view! {
        <div class="app-page-head">
            <h1 class="m-heading-page app-break" id="page-heading">
                "Företag"
            </h1>
            <a class="m-button m-button--md m-button--primary" href="/foretag/nytt">
                <Plus size=18 attr:aria-hidden="true" />
                "Registrera företag"
            </a>
        </div>
        <div class="m-rule-double" aria-hidden="true"></div>
        <p class="page-text">"Företag och föreningar du sköter ekonomin för i Maya."</p>
        <section class="m-card m-card--flush">
            <div class="m-table-scroll">
                <table class="m-table m-table--stack app-org-table" aria-labelledby="page-heading">
                    <thead>
                        <tr>
                            <th scope="col" style="width: 50%">"Namn"</th>
                            <th scope="col" style="width: 25%">"Organisationsnummer"</th>
                            <th scope="col" style="width: 25%">"Registrerat i Maya"</th>
                        </tr>
                    </thead>
                    <tbody>
                        {list
                            .into_iter()
                            .map(|row| {
                                view! {
                                    <tr>
                                        <th class="m-table__wrap" scope="row">
                                            <a href=format!("/foretag/{}", row.id)>{row.name}</a>
                                        </th>
                                        <td data-label="Organisationsnummer">
                                            <span class="m-num">{row.organisationsnummer}</span>
                                        </td>
                                        <td data-label="Registrerat i Maya">
                                            <span class="m-num">{row.registered_on}</span>
                                        </td>
                                    </tr>
                                }
                            })
                            .collect_view()}
                    </tbody>
                </table>
            </div>
        </section>
    }
}
