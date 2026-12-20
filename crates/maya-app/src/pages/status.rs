use leptos::prelude::*;
use leptos_meta::Title;
use lucide_leptos::CircleAlert;
use serde::{Deserialize, Serialize};

/// Statusen som sidan visar den, med tiderna i svensk tid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusView {
    pub version: String,
    pub schema_version: i64,
    pub created_at: String,
    pub checked_at: String,
}

#[server(prefix = "/api", endpoint = "system_status", client = crate::auth::client::AuthClient)]
pub async fn fetch_status() -> Result<StatusView, ServerFnError> {
    use crate::time;

    let db = expect_context::<maya_core::Database>();
    let status = maya_core::system_status(&db).await.map_err(|error| {
        // Orsaken hör hemma i loggen, inte i webbläsaren.
        tracing::error!("{error}");
        ServerFnError::new("statusen gick inte att läsa")
    })?;
    Ok(StatusView {
        version: status.version.to_owned(),
        schema_version: status.schema_version,
        created_at: time::to_minute(status.created_at),
        checked_at: time::to_second(jiff::Timestamp::now()),
    })
}

/// Startsidan.
#[component]
pub fn StatusPage() -> impl IntoView {
    let status = Resource::new(|| (), |()| fetch_status());

    view! {
        <Title text="Systemstatus – Maya" />
        <h1 class="m-heading-page">"Systemstatus"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <Suspense fallback=|| {
            view! { <p class="page-text">"Hämtar statusen …"</p> }
        }>
            {move || Suspend::new(async move { view! { <StatusCard initial=status.await.ok() /> } })}
        </Suspense>
    }
}

/// Kortet med statusen. `initial` är `None` om den inte gick att hämta.
#[component]
fn StatusCard(initial: Option<StatusView>) -> impl IntoView {
    let failed = RwSignal::new(initial.is_none());
    let status = RwSignal::new(initial);
    // Vid fel står de gamla värdena kvar, men inte chipet "Igång".
    let refresh = Action::new(move |(): &()| async move {
        match fetch_status().await {
            Ok(new) => {
                status.set(Some(new));
                failed.set(false);
            }
            Err(_) => failed.set(true),
        }
    });

    view! {
        <section class="m-card status-card" aria-labelledby="status-heading">
            <div class="status-card__head">
                <h2 class="m-heading-card" id="status-heading">
                    "Servern"
                </h2>
                <Show when=move || status.read().is_some() && !failed.get()>
                    <span class="m-chip m-chip--success">"Igång"</span>
                </Show>
                <button
                    class="m-button m-button--secondary status-card__refresh"
                    type="button"
                    on:click=move |_| {
                        refresh.dispatch(());
                    }
                >
                    "Uppdatera"
                </button>
            </div>
            <Show when=move || failed.get()>
                <div class="m-notice m-notice--danger" role="alert">
                    <CircleAlert size=18 attr:aria-hidden="true" />
                    <span>
                        "Statusen gick inte att hämta. Kontrollera att servern är igång och försök igen."
                    </span>
                </div>
            </Show>
            {move || {
                status
                    .get()
                    .map(|status| {
                        view! {
                            <dl class="status-card__values">
                                <Value label="Version" value=status.version />
                                <Value
                                    label="Schemaversion"
                                    value=status.schema_version.to_string()
                                />
                                <Value label="Databasen skapades" value=status.created_at />
                                <Value label="Senast kontrollerad" value=status.checked_at />
                            </dl>
                        }
                    })
            }}
        </section>
    }
}

#[component]
fn Value(label: &'static str, value: String) -> impl IntoView {
    view! {
        <div>
            <dt>{label}</dt>
            <dd class="m-num">{value}</dd>
        </div>
    }
}
