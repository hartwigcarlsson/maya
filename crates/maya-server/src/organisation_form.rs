//! Formulären för företag utan JavaScript (krav W34). Ett vanligt POST går till sidans egen
//! adress. Fel ger en ny rendering av sidan med felen och värdena kvar.
//!
//! En `ActionForm` mot en server function räcker inte: utan JavaScript svarar server_fn med en
//! omdirigering tillbaka till sidan, och de ifyllda värdena följer inte med (risk R1).

use axum::{
    Form,
    body::Body,
    extract::{Request, State},
    http::request::Parts,
    response::{IntoResponse, Response},
};
use leptos::prelude::*;
use maya_app::{
    organisation::{PostedForm, empty_fields},
    shell,
};
use serde::Deserialize;

use crate::http::Pages;

/// Fälten som formuläret skickar. Ett fält som saknas räknas som tomt.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Fields {
    organisationsnummer: String,
    namn: String,
}

/// `POST /foretag/nytt`.
pub async fn post_new(
    State(pages): State<Pages>,
    parts: Parts,
    Form(fields): Form<Fields>,
) -> Response {
    let errors = empty_fields(&fields.organisationsnummer, &fields.namn);
    let posted = PostedForm {
        organisationsnummer: fields.organisationsnummer,
        namn: fields.namn,
        errors,
        failed: false,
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
