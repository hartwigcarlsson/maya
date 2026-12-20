use leptos::prelude::*;
use leptos_meta::Title;

/// Visas för en okänd sökväg, med statuskoden 404.
#[component]
pub fn NotFoundPage() -> impl IntoView {
    #[cfg(feature = "ssr")]
    if let Some(response) = use_context::<leptos_axum::ResponseOptions>() {
        response.set_status(http::StatusCode::NOT_FOUND);
    }

    view! {
        <Title text="Sidan finns inte – Maya" />
        <h1 class="m-heading-page">"Sidan finns inte"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <p class="page-text">
            "Kontrollera adressen eller " <a href="/">"gå till startsidan"</a> "."
        </p>
    }
}
