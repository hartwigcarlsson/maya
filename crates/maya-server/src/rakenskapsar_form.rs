//! Formuläret för det första räkenskapsåret utan JavaScript (krav S25), och
//! `/foretag/<id>/rakenskapsar` (krav S27).
//!
//! Ett vanligt POST går till sidans egen adress. Fel ger en ny rendering av sidan med felen och
//! värdena kvar, som formulären för företag i `organisation_form`.

use axum::{
    Form,
    body::Body,
    extract::{Path, Request, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use leptos::prelude::*;
use maya_app::{
    rakenskapsar::{FirstOutcome, PostedYear, YearInput, add_first, notice_cookie},
    shell,
};
use maya_core::{
    auth::Session,
    organisation::{OrganisationId, Organisations},
};
use serde::Deserialize;
use tracing::error;

use crate::http::Pages;

/// Fälten som formuläret skickar. Ett fält som saknas räknas som tomt, och kryssrutan skickas
/// bara när den är ikryssad.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Fields {
    foretagsform: String,
    svar: String,
    forsta: Option<String>,
    start: String,
    slut: String,
}

fn user(parts: &Parts) -> Option<maya_core::auth::UserId> {
    // Grinden släpper inte igenom en begäran hit utan session.
    parts
        .extensions
        .get::<Session>()
        .map(|session| session.user.id)
}

fn see_other(location: &str, cookie: Option<String>) -> Response {
    let mut response = Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(header::LOCATION, location);
    if let Some(cookie) = cookie {
        response = response.header(header::SET_COOKIE, cookie);
    }
    response.body(Body::empty()).expect("svaret är giltigt")
}

/// `POST /foretag/<id>/rakenskapsar/nytt`. Efter ett tillagt år leder svaret till företagets
/// sida med beskedet i W69, annars renderas samma sida med felen och värdena.
pub async fn post(
    State(pages): State<Pages>,
    Path(id): Path<String>,
    parts: Parts,
    Form(fields): Form<Fields>,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let input = YearInput {
        foretagsform: fields.foretagsform,
        svar: fields.svar,
        forsta: fields.forsta.is_some(),
        start: fields.start,
        slut: fields.slut,
    };
    let (errors, failed) = match add_first(pages.db(), pages.auth(), user, &id, &input).await {
        FirstOutcome::Added(id) => {
            return see_other(
                &format!("/foretag/{id}"),
                Some(notice_cookie(Some(&id), pages.secure())),
            );
        }
        // Ett år finns redan, till exempel från en flik som öppnades före tillägget.
        FirstOutcome::HasYear(id) => return see_other(&format!("/foretag/{id}"), None),
        FirstOutcome::Invalid(errors) => (errors, false),
        // Sidan visar då att den inte finns, med 404.
        FirstOutcome::NotFound => (Default::default(), false),
        FirstOutcome::Failed => (Default::default(), true),
    };
    let posted = PostedYear {
        input,
        errors,
        failed,
    };
    render(pages, parts, Some(posted)).await
}

/// `GET /foretag/<id>/rakenskapsar` leder till företagets sida, med samma kontroll som
/// formuläret (krav S27). Ett okänt företag ger sidan för en okänd sökväg.
pub async fn redirect(
    State(pages): State<Pages>,
    Path(id): Path<String>,
    parts: Parts,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if let Some(id) = OrganisationId::parse(&id) {
        match Organisations::new(pages.db()).get(user, &id).await {
            Ok(Some(_)) => return see_other(&format!("/foretag/{id}"), None),
            Ok(None) => {}
            Err(read_error) => {
                error!("{read_error}");
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        }
    }
    render(pages, parts, None).await
}

/// Renderar sidan i `parts` på nytt, med formuläret som skickades.
async fn render(pages: Pages, parts: Parts, posted: Option<PostedYear>) -> Response {
    let options = pages.options.clone();
    let handler = leptos_axum::render_app_async_with_context(
        move || {
            pages.provide();
            if let Some(posted) = posted.clone() {
                provide_context(posted);
            }
        },
        move || shell(options.clone()),
    );
    handler(Request::from_parts(parts, Body::empty()))
        .await
        .into_response()
}
