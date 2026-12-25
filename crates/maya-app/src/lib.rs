//! Webbgränssnittet: HTML-skalet, routern och sidorna.

// Leptos bygger djupt nästlade typer.
#![recursion_limit = "256"]

#[cfg(feature = "ssr")]
pub mod time;

pub mod auth;
pub mod kontoplan;
pub mod leverantor;
pub mod oauth;
pub mod organisation;
mod pages;
pub mod rakenskapsar;

use leptos::prelude::*;
use leptos_meta::{MetaTags, Stylesheet, Title, provide_meta_context};
use leptos_router::{
    SsrMode,
    components::{Route, Router, Routes},
    hooks::use_location,
    path,
};
use pages::{
    AccountPage, AuthorizePage, CreateAccountPage, EditLeverantorSida, KontoSida, KontoplanSida,
    LeverantorSida, LeverantorerSida, LoginPage, NewBetalkontoSida, NewKontoSida, NewKontoplanPage,
    NewLeverantorSida, NewOrganisationPage, NewRakenskapsarPage, NotFoundPage, OrganisationPage,
    OrganisationsPage, RemoveLeverantorSida, StatusPage,
};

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
            <TopMenu />
            <main class="m-page">
                <Routes fallback=NotFoundPage>
                    // Async: sidan skickas när all data finns, så att den går att läsa utan JavaScript.
                    <Route path=path!("/") view=StatusPage ssr=SsrMode::Async />
                    <Route path=path!("/logga-in") view=LoginPage />
                    <Route path=path!("/skapa-konto") view=CreateAccountPage ssr=SsrMode::Async />
                    <Route path=path!("/konto") view=AccountPage ssr=SsrMode::Async />
                    <Route
                        path=path!("/oauth/authorize")
                        view=AuthorizePage
                        ssr=SsrMode::Async
                    />
                    <Route path=path!("/foretag") view=OrganisationsPage ssr=SsrMode::Async />
                    <Route
                        path=path!("/foretag/nytt")
                        view=NewOrganisationPage
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id")
                        view=OrganisationPage
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/rakenskapsar/nytt")
                        view=NewRakenskapsarPage
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/kontoplan")
                        view=KontoplanSida
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/kontoplan/ny")
                        view=NewKontoplanPage
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/kontoplan/nytt-konto")
                        view=NewKontoSida
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/kontoplan/konto/:nummer")
                        view=KontoSida
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/leverantorer")
                        view=LeverantorerSida
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/leverantorer/ny")
                        view=NewLeverantorSida
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/leverantorer/:nummer")
                        view=LeverantorSida
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/leverantorer/:nummer/andra")
                        view=EditLeverantorSida
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/leverantorer/:nummer/betalkonto")
                        view=NewBetalkontoSida
                        ssr=SsrMode::Async
                    />
                    <Route
                        path=path!("/foretag/:id/leverantorer/:nummer/ta-bort")
                        view=RemoveLeverantorSida
                        ssr=SsrMode::Async
                    />
                </Routes>
            </main>
        </Router>
    }
}

/// Toppmenyn (krav W19, W25 och W42). På `/logga-in`, `/skapa-konto` och `/oauth/authorize`,
/// och utan session, bara ordmärket.
#[component]
fn TopMenu() -> impl IntoView {
    let user = Resource::new(|| (), |()| auth::current_user());
    let location = use_location();
    let path = move || location.pathname.get();
    let open_page = move || {
        matches!(
            path().as_str(),
            "/logga-in" | "/skapa-konto" | "/oauth/authorize"
        )
    };
    let current = move |page: &'static str| move || (path() == page).then_some("page");
    // "Företag" är aktiv på /foretag och alla sidor under den (krav W25).
    let in_section = move |section: &'static str| {
        move || {
            let path = path();
            let below = path
                .strip_prefix(section)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
            below.then_some("page")
        }
    };

    view! {
        <header class="m-nav app-nav">
            <span class="m-wordmark">"maya"</span>
            <Suspense>
                {move || Suspend::new(async move {
                    let user = user.await.ok().flatten().filter(|_| !open_page());
                    user.map(|user| {
                        let label = format!("Konto, {}", user.name);
                        view! {
                            <nav class="m-nav__links" aria-label="Huvudmeny">
                                <a class="m-nav__link" href="/" aria-current=current("/")>
                                    "Systemstatus"
                                </a>
                                <a
                                    class="m-nav__link"
                                    href="/foretag"
                                    aria-current=in_section("/foretag")
                                >
                                    "Företag"
                                </a>
                            </nav>
                            <div class="app-nav__account">
                                <form class="app-nav__logout" method="post" action="/api/logout">
                                    <button class="m-button m-button--ghost" type="submit">
                                        "Logga ut"
                                    </button>
                                </form>
                                <a class="m-avatar" href="/konto" aria-label=label>
                                    {user.initials}
                                </a>
                            </div>
                        }
                    })
                })}
            </Suspense>
        </header>
    }
}
