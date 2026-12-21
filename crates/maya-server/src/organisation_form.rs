//! Formulären för företag utan JavaScript (krav W34). Ett vanligt POST går till sidans egen
//! adress. Fel ger en ny rendering av sidan med felen och värdena kvar.
//!
//! En `ActionForm` mot en server function räcker inte: utan JavaScript svarar server_fn med en
//! omdirigering tillbaka till sidan, och de ifyllda värdena följer inte med (risk R1).

use axum::{
    Form,
    body::Body,
    extract::{Request, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use leptos::prelude::*;
use maya_app::{
    organisation::{Outcome, PostedForm, notice_cookie, register},
    shell,
};
use maya_core::auth::Session;
use serde::Deserialize;

use crate::http::Pages;

/// Fälten som formuläret skickar. Ett fält som saknas räknas som tomt.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Fields {
    organisationsnummer: String,
    namn: String,
}

/// `POST /foretag/nytt` och `POST /foretag`, i välkomstläget. Efter en lyckad registrering
/// leder svaret till företagets sida, annars renderas samma sida med felen och värdena.
pub async fn post(
    State(pages): State<Pages>,
    parts: Parts,
    Form(fields): Form<Fields>,
) -> Response {
    // Grinden släpper inte igenom ett POST hit utan session.
    let Some(user) = parts
        .extensions
        .get::<Session>()
        .map(|session| session.user.id)
    else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let (errors, failed) =
        match register(pages.db(), user, &fields.organisationsnummer, &fields.namn).await {
            Outcome::Registered(id) => {
                return Response::builder()
                    .status(StatusCode::SEE_OTHER)
                    .header(header::LOCATION, format!("/foretag/{id}"))
                    .header(header::SET_COOKIE, notice_cookie(Some(&id), pages.secure()))
                    .body(Body::empty())
                    .expect("svaret är giltigt");
            }
            Outcome::Invalid(errors) => (errors, false),
            Outcome::Failed => (Default::default(), true),
        };
    let posted = PostedForm {
        organisationsnummer: fields.organisationsnummer,
        namn: fields.namn,
        errors,
        failed,
    };
    render(pages, parts, posted).await
}

/// Renderar sidan i `parts` på nytt med formuläret som skickades.
async fn render(pages: Pages, parts: Parts, posted: PostedForm) -> Response {
    let options = pages.options.clone();
    let handler = leptos_axum::render_app_async_with_context(
        move || {
            pages.provide();
            provide_context(posted.clone());
        },
        move || shell(options.clone()),
    );
    handler(Request::from_parts(parts, Body::empty()))
        .await
        .into_response()
}
