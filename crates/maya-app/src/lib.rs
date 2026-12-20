//! Webbgränssnittet: HTML-skalet, routern och sidorna.

// Leptos bygger djupt nästlade typer.
#![recursion_limit = "256"]

#[cfg(feature = "ssr")]
pub mod time;

pub mod auth;
mod pages;

use leptos::prelude::*;
use leptos_meta::{MetaTags, Stylesheet, Title, provide_meta_context};
use leptos_router::{
    SsrMode,
    components::{Route, Router, Routes},
    path,
};
use pages::{AccountPage, CreateAccountPage, LoginPage, NotFoundPage, StatusPage};

/// HTML-dokumentet runt appen. Renderas bara på servern.
pub fn shell(options: LeptosOptions) -> impl IntoView {
    view! {
        <!DOCTYPE html>
        <html lang="sv">
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1" />
                // Ingen ikon ännu. Utan raden frågar webbläsaren efter /favicon.ico och får 404.
                <link rel="icon" href="data:," />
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
            <header class="m-nav app-nav">
                <span class="m-wordmark">"maya"</span>
            </header>
            <main class="m-page">
                <Routes fallback=NotFoundPage>
                    // Async: sidan skickas när all data finns, så att den går att läsa utan JavaScript.
                    <Route path=path!("/") view=StatusPage ssr=SsrMode::Async />
                    <Route path=path!("/logga-in") view=LoginPage />
                    <Route path=path!("/skapa-konto") view=CreateAccountPage />
                    <Route path=path!("/konto") view=AccountPage ssr=SsrMode::Async />
                </Routes>
            </main>
        </Router>
    }
}
