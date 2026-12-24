//! Formulären för kontoplanen utan JavaScript (krav S30 och S31). Ett vanligt POST går till
//! sidans egen adress. Efter en ändring leder svaret till kontoplanen med beskedet i en cookie
//! (krav S29), och fel ger en ny rendering av sidan med felen och värdena kvar.

use axum::{
    Form,
    body::Body,
    extract::{Path, Request, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use leptos::prelude::*;
use maya_app::{
    kontoplan::{
        AddOutcome, ChangeOutcome, CreateOutcome, KontoFalt, PostedKonto, PostedKontoplan,
        PostedNyttKonto, add, cancel_location, change, create,
    },
    shell,
};
use maya_core::auth::{Session, UserId};
use serde::Deserialize;

use crate::http::Pages;

/// Fälten som formulären skickar. Ett fält som saknas räknas som tomt, och kryssrutan och
/// "Avbryt" skickas bara när de används.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Fields {
    nummer: String,
    namn: String,
    aktiv: Option<String>,
    avbryt: Option<String>,
}

fn user(parts: &Parts) -> Option<UserId> {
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

/// `POST /foretag/<id>/kontoplan/ny` (krav S30).
pub async fn create_post(
    State(pages): State<Pages>,
    Path(id): Path<String>,
    parts: Parts,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match create(pages.db(), pages.auth(), user, &id, pages.secure()).await {
        CreateOutcome::Done { location, cookie } => see_other(&location, Some(cookie)),
        // Sidan visar då att den inte finns, med 404.
        CreateOutcome::NotFound => render(pages, parts, |_| {}).await,
        CreateOutcome::Failed => {
            render(pages, parts, |_| {
                provide_context(PostedKontoplan { failed: true })
            })
            .await
        }
    }
}

/// `POST /foretag/<id>/kontoplan/nytt-konto` (krav S31 och W75).
pub async fn add_post(
    State(pages): State<Pages>,
    Path(id): Path<String>,
    parts: Parts,
    Form(fields): Form<Fields>,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if fields.avbryt.is_some() {
        // Samma kontroll av företaget som sidan, så att ett okänt företag ger 404.
        if let Some(id) = maya_core::organisation::OrganisationId::parse(&id)
            && let Ok(Some(_)) = maya_core::organisation::Organisations::new(pages.db())
                .get(user, &id)
                .await
        {
            return see_other(&format!("/foretag/{id}/kontoplan"), None);
        }
        return render(pages, parts, |_| {}).await;
    }
    let posted = match add(
        pages.db(),
        pages.auth(),
        user,
        &id,
        &fields.nummer,
        &fields.namn,
        pages.secure(),
    )
    .await
    {
        AddOutcome::Done { location, cookie } => return see_other(&location, Some(cookie)),
        AddOutcome::NoKontoplan { location } => return see_other(&location, None),
        AddOutcome::Invalid(errors) => PostedNyttKonto {
            nummer: fields.nummer,
            namn: fields.namn,
            errors,
            failed: false,
        },
        AddOutcome::NotFound => return render(pages, parts, |_| {}).await,
        AddOutcome::Failed => PostedNyttKonto {
            nummer: fields.nummer,
            namn: fields.namn,
            failed: true,
            ..PostedNyttKonto::default()
        },
    };
    render(pages, parts, move |_| provide_context(posted.clone())).await
}

/// `POST /foretag/<id>/kontoplan/konto/<nummer>` (krav S31, W76 och J9).
pub async fn change_post(
    State(pages): State<Pages>,
    Path((id, nummer)): Path<(String, String)>,
    parts: Parts,
    Form(fields): Form<Fields>,
) -> Response {
    let Some(user) = user(&parts) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let aktiv = fields.aktiv.is_some();
    let outcome = if fields.avbryt.is_some() {
        cancel_location(pages.db(), pages.auth(), user, &id, &nummer, pages.secure()).await
    } else {
        change(
            pages.db(),
            pages.auth(),
            user,
            &id,
            &nummer,
            KontoFalt {
                namn: &fields.namn,
                aktiv,
            },
            pages.secure(),
        )
        .await
    };
    let posted = match outcome {
        ChangeOutcome::Done { location, cookie } => return see_other(&location, Some(cookie)),
        ChangeOutcome::NoKontoplan { location } => return see_other(&location, None),
        ChangeOutcome::Invalid(error) => PostedKonto {
            namn: fields.namn,
            aktiv,
            error: Some(error),
            failed: false,
        },
        ChangeOutcome::NotFound => return render(pages, parts, |_| {}).await,
        ChangeOutcome::Failed => PostedKonto {
            namn: fields.namn,
            aktiv,
            error: None,
            failed: true,
        },
    };
    render(pages, parts, move |_| provide_context(posted.clone())).await
}

/// Renderar sidan i `parts` på nytt. `provide` lägger formuläret som skickades i context.
async fn render(
    pages: Pages,
    parts: Parts,
    provide: impl Fn(()) + Clone + Send + Sync + 'static,
) -> Response {
    let options = pages.options.clone();
    let handler = leptos_axum::render_app_async_with_context(
        move || {
            pages.provide();
            provide(());
        },
        move || shell(options.clone()),
    );
    handler(Request::from_parts(parts, Body::empty()))
        .await
        .into_response()
}
