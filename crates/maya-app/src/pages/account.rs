use leptos::prelude::*;
use leptos_meta::Title;

/// `/konto`. Fylls i etapp 6.
#[component]
pub fn AccountPage() -> impl IntoView {
    view! {
        <Title text="Konto – Maya" />
        <h1 class="m-heading-page">"Konto"</h1>
    }
}
