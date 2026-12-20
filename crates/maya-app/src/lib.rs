//! Webbgränssnittet: HTML-skalet, routern och sidorna.

// Leptos bygger djupt nästlade typer.
#![recursion_limit = "256"]

use leptos::prelude::*;
use leptos_meta::{MetaTags, Stylesheet, Title, provide_meta_context};
use leptos_router::{
    SsrMode,
    components::{Route, Router, Routes},
    path,
};

/// HTML-dokumentet runt appen. Renderas bara på servern.
pub fn shell(options: LeptosOptions) -> impl IntoView {
    view! {
        <!DOCTYPE html>
        <html lang="sv">
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1" />
                <AutoReload options=options.clone() />
                <HydrationScripts options />
                <MetaTags />
            </head>
            <body class="m-root">
                <App />
            </body>
        </html>
    }
}

#[component]
pub fn App() -> impl IntoView {
    provide_meta_context();

    view! {
        <Stylesheet id="maya" href="/pkg/maya.css" />
        <Title text="Maya" />
        <Router>
            <header class="m-nav">
                <span class="m-wordmark">"maya"</span>
            </header>
            <Routes fallback=|| ()>
                // Async: sidan skickas när all data finns, så att den går att läsa utan JavaScript.
                <Route path=path!("/") view=|| () ssr=SsrMode::Async />
            </Routes>
        </Router>
    }
}
