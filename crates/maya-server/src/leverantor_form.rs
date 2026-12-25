//! Formulären för leverantörerna (krav S36). Ett vanligt POST går till sidans egen adress. Efter en
//! ändring svarar servern 303 med beskedet i en cookie, och fel ger en ny rendering av sidan med
//! felen och värdena kvar.

use axum::{
    Form,
    body::Body,
    extract::{Path, Request, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use leptos::prelude::*;
use maya_app::{
    leverantor::{Falt, PostedLeverantor, RegisterOutcome, register},
    shell,
};
use maya_core::auth::{Session, UserId};

use crate::http::Pages;

fn user(parts: &Parts) -> Option<UserId> {
    // Grinden släpper inte igenom en begäran hit utan session.
    parts
        .extensions
        .get::<Session>()
        .map(|session| session.user.id)
}

fn see_other(location: &str, cookie: &str) -> Response {
    Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(header::LOCATION, location)
        .header(header::SET_COOKIE, cookie)
        .body(Body::empty())
        .expect("svaret är giltigt")
}

/// `POST /foretag/<id>/leverantorer/ny` (krav S36, W90 och W91).
pub async fn register_post(
    State(pages): State<Pages>,
    Path(id): Path<String>,
    parts: Parts,
    Form(falt): Form<Falt>,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let (fel, failed) =
        match register(pages.db(), pages.auth(), user, &id, &falt, pages.secure()).await {
            RegisterOutcome::Done { location, cookie } => return see_other(&location, &cookie),
            // Sidan visar då att den inte finns, med 404.
            RegisterOutcome::NotFound => return render(pages, parts, || {}).await,
            RegisterOutcome::Invalid(fel) => (fel, false),
            RegisterOutcome::Failed => (Vec::new(), true),
        };
    let posted = PostedLeverantor { falt, fel, failed };
    render(pages, parts, move || provide_context(posted.clone())).await
}

/// Renderar sidan i `parts` på nytt. `provide` lägger formuläret som skickades i context.
async fn render(
    pages: Pages,
    parts: Parts,
    provide: impl Fn() + Clone + Send + Sync + 'static,
) -> Response {
    let options = pages.options.clone();
    let handler = leptos_axum::render_app_async_with_context(
        move || {
            pages.provide();
            provide();
        },
        move || shell(options.clone()),
    );
    handler(Request::from_parts(parts, Body::empty()))
        .await
        .into_response()
}
