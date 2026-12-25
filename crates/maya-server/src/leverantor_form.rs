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
    leverantor::{
        Beslut, Falt, Handling, HandlingOutcome, Outcome, PostedHandling, PostedLeverantor,
        add_betalkonto, beslut, change, handla, register, remove,
    },
    shell,
};
use maya_core::auth::{Session, UserId};
use serde::Deserialize;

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
    let outcome = register(pages.db(), pages.auth(), user, &id, &falt, pages.secure()).await;
    respond(pages, parts, falt, outcome).await
}

/// `POST /foretag/<id>/leverantorer/<nummer>/andra` (krav V19, W93 och W99).
pub async fn change_post(
    State(pages): State<Pages>,
    Path((id, nummer)): Path<(String, String)>,
    parts: Parts,
    Form(falt): Form<Falt>,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let (db, auth, secure) = (pages.db(), pages.auth(), pages.secure());
    let outcome = change(db, auth, user, &id, &nummer, &falt, secure).await;
    respond(pages, parts, falt, outcome).await
}

/// `POST /foretag/<id>/leverantorer/<nummer>/betalkonto` (krav W106).
pub async fn betalkonto_post(
    State(pages): State<Pages>,
    Path((id, nummer)): Path<(String, String)>,
    parts: Parts,
    Form(falt): Form<Falt>,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let (db, auth, secure) = (pages.db(), pages.auth(), pages.secure());
    let outcome = add_betalkonto(db, auth, user, &id, &nummer, &falt, secure).await;
    respond(pages, parts, falt, outcome).await
}

/// Knapparna på leverantörens sida. Allt annat i formuläret bortses från.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct HandlingForm {
    handling: String,
    /// Betalkontots id.
    betalkonto: String,
}

/// `POST /foretag/<id>/leverantorer/<nummer>`: inaktivera, aktivera, "Gör till förvalt" och "Ta
/// bort" för ett betalkonto (krav W92 och W106).
pub async fn handling_post(
    State(pages): State<Pages>,
    Path((id, nummer)): Path<(String, String)>,
    parts: Parts,
    Form(form): Form<HandlingForm>,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(handling) = Handling::parse(&form.handling) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (db, auth, secure) = (pages.db(), pages.auth(), pages.secure());
    let leverantor = (id.as_str(), nummer.as_str());
    let outcome = handla(
        db,
        auth,
        user,
        leverantor,
        handling,
        &form.betalkonto,
        secure,
    )
    .await;
    respond_handling(pages, parts, outcome).await
}

/// `POST /foretag/<id>/leverantorer/<nummer>/ta-bort` (krav V17 och W95).
pub async fn remove_post(
    State(pages): State<Pages>,
    Path((id, nummer)): Path<(String, String)>,
    parts: Parts,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let (db, auth, secure) = (pages.db(), pages.auth(), pages.secure());
    let outcome = remove(db, auth, user, (&id, &nummer), secure).await;
    respond_handling(pages, parts, outcome).await
}

/// Knapparna för förslagen på listan. Bara förslagets id läses, allt annat bortses från (krav S38).
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct BeslutForm {
    handling: String,
    /// Förslagets id.
    forslag: String,
}

/// `POST /foretag/<id>/leverantorer`: "Godkänn", "Avvisa" och "Ångra" (krav S38 och W104).
pub async fn beslut_post(
    State(pages): State<Pages>,
    Path(id): Path<String>,
    parts: Parts,
    Form(form): Form<BeslutForm>,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(handling) = Beslut::parse(&form.handling) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (db, auth, secure) = (pages.db(), pages.auth(), pages.secure());
    let outcome = beslut(db, auth, user, &id, handling, &form.forslag, secure).await;
    respond_handling(pages, parts, outcome).await
}

/// Svaret på ett formulär med fält: 303, eller sidan igen med felen och värdena kvar.
async fn respond(pages: Pages, parts: Parts, falt: Falt, outcome: Outcome) -> Response {
    let posted = match outcome {
        Outcome::Done { location, cookie } => return see_other(&location, &cookie),
        // Sidan visar då att den inte finns, med 404.
        Outcome::NotFound => return render(pages, parts, || {}).await,
        Outcome::Invalid(fel) => PostedLeverantor {
            falt,
            fel,
            ..PostedLeverantor::default()
        },
        Outcome::Samtidigt { falt, samtidigt } => PostedLeverantor {
            falt: *falt,
            samtidigt: Some(samtidigt),
            ..PostedLeverantor::default()
        },
        Outcome::Failed => PostedLeverantor {
            falt,
            failed: true,
            ..PostedLeverantor::default()
        },
    };
    render(pages, parts, move || provide_context(posted.clone())).await
}

/// Svaret på en knapp: 303, eller sidan igen med ett fel.
async fn respond_handling(pages: Pages, parts: Parts, outcome: HandlingOutcome) -> Response {
    match outcome {
        HandlingOutcome::Done { location, cookie } => see_other(&location, &cookie),
        HandlingOutcome::NotFound => render(pages, parts, || {}).await,
        HandlingOutcome::Ogiltig => StatusCode::BAD_REQUEST.into_response(),
        HandlingOutcome::Failed => {
            render(pages, parts, || {
                provide_context(PostedHandling { failed: true })
            })
            .await
        }
    }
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
