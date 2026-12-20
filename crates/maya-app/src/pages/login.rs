use leptos::prelude::*;
use leptos_meta::Title;

/// `/logga-in`. Fylls i etapp 6.
#[component]
pub fn LoginPage() -> impl IntoView {
    view! {
        <Title text="Logga in – Maya" />
        <h1 class="m-heading-page">"Logga in"</h1>
    }
}
