//! Serverdelen av företagens server functions, och registreringen som formulären utan
//! JavaScript i maya-server också använder.

use http::{HeaderValue, header, request::Parts};
use leptos::prelude::*;
use leptos_axum::ResponseOptions;
use maya_core::{
    Database,
    auth::{Auth, Url, UserId},
    forslag::Forslag,
    kontoplan::{Filter, Kontoplan},
    leverantor::{self, Leverantorer},
    organisation::{
        self as core, FieldErrors, NumberProblem, OrganisationId, Organisations, RegisterError,
    },
};
use tracing::error;

use super::{
    FormErrors, KontoplanKort, NameError, NumberError, OrganisationRow, OrganisationView,
    Registration,
};
use crate::{
    auth::{Problem, current_session},
    leverantor::LeverantorerKort,
    time,
};

/// Cookien som säger att ett företag just har registrerats, med dess id (krav W35). Den
/// läses och tas bort när företagets sida hämtas, så att beskedet bara visas en gång.
pub const NOTICE_COOKIE: &str = "maya_registrerat";
/// Cookien gäller en minut, tiden det tar att komma fram till företagets sida.
const NOTICE_MAX_AGE: u32 = 60;

/// Hur en registrering gick.
#[derive(Debug)]
pub enum Outcome {
    Registered(OrganisationId),
    Invalid(FormErrors),
    /// Något annat än fälten. Orsaken står i serverns logg.
    Failed,
}

/// Registrerar ett företag åt användaren. Samma för server function och för formulären utan
/// JavaScript.
pub async fn register(
    db: &Database,
    user: UserId,
    organisationsnummer: &str,
    namn: &str,
) -> Outcome {
    match Organisations::new(db)
        .register(user, organisationsnummer, namn)
        .await
    {
        Ok(registered) => Outcome::Registered(registered.id),
        Err(RegisterError::Fields(fields)) => Outcome::Invalid(form_errors(fields)),
        Err(other) => {
            error!(
                user_id = user.0,
                "företaget gick inte att registrera: {other}"
            );
            Outcome::Failed
        }
    }
}

/// `Set-Cookie` för beskedet, med företagets id. Tom `id` och `Max-Age=0` tar bort den.
pub fn notice_cookie(id: Option<&OrganisationId>, secure: bool) -> String {
    let (value, max_age) = match id {
        Some(id) => (id.as_str(), NOTICE_MAX_AGE),
        None => ("", 0),
    };
    let mut cookie =
        format!("{NOTICE_COOKIE}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

fn form_errors(fields: FieldErrors) -> FormErrors {
    FormErrors {
        number: fields.number.map(|problem| match problem {
            NumberProblem::Invalid(core::NumberError::Missing) => NumberError::Missing,
            NumberProblem::Invalid(core::NumberError::Length) => NumberError::Length,
            NumberProblem::Invalid(core::NumberError::CheckDigit) => NumberError::CheckDigit,
            NumberProblem::Invalid(core::NumberError::Personnummer) => NumberError::Personnummer,
            NumberProblem::Taken { id, name } => NumberError::Taken {
                id: id.to_string(),
                name,
            },
            NumberProblem::TakenByOther => NumberError::TakenByOther,
        }),
        name: fields.name.map(|error| match error {
            core::NameError::Missing => NameError::Missing,
            core::NameError::TooLong => NameError::TooLong,
        }),
    }
}

fn user() -> Result<UserId, ServerFnError> {
    // Grinden släpper inte igenom anrop till /api/ utan session, så det här händer inte.
    current_session()
        .map(|session| session.user.id)
        .ok_or_else(|| Problem::Failed.into_error())
}

fn organisations_in_context() -> Organisations {
    Organisations::new(&expect_context::<Database>())
}

fn secure() -> bool {
    use_context::<Url>().is_some_and(|url| url.scheme() == "https")
}

fn set_cookie(value: &str) {
    if let Some(response) = use_context::<ResponseOptions>() {
        response.append_header(
            header::SET_COOKIE,
            HeaderValue::from_str(value).expect("cookien är giltig"),
        );
    }
}

/// Id:t i cookien för beskedet, om webbläsaren har den.
fn notice_id() -> Option<String> {
    let parts = use_context::<Parts>()?;
    axum_extra::extract::CookieJar::from_headers(&parts.headers)
        .get(NOTICE_COOKIE)
        .map(|cookie| cookie.value().to_owned())
}

fn failed(error: impl std::fmt::Display) -> ServerFnError {
    error!("{error}");
    Problem::Failed.into_error()
}

pub async fn organisations() -> Result<Vec<OrganisationRow>, ServerFnError> {
    let user = user()?;
    let organisations = organisations_in_context()
        .list(user)
        .await
        .map_err(failed)?;
    Ok(organisations
        .into_iter()
        .map(|organisation| OrganisationRow {
            id: organisation.id.to_string(),
            name: organisation.name,
            organisationsnummer: organisation.organisationsnummer.to_string(),
            registered_on: time::to_day(organisation.registered_at),
        })
        .collect())
}

pub async fn organisation(id: String) -> Result<Option<OrganisationView>, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(None);
    };
    let Some(organisation) = organisations_in_context()
        .get(user, &id)
        .await
        .map_err(failed)?
    else {
        return Ok(None);
    };
    let db = expect_context::<Database>();
    let clock = expect_context::<Auth>().clock().clone();
    let kontoplan = match Kontoplan::new(&db, clock.clone())
        .read(user, &id, &Filter::default())
        .await
        .map_err(failed)?
        .kontoplan
    {
        Some(kontoplan) => Some(KontoplanKort {
            konton: kontoplan.totalt,
            inaktiva: kontoplan.inaktiva,
            forslag: Forslag::new(&db, clock.clone())
                .read(user, &id)
                .await
                .map_err(failed)?
                .vantar
                .len(),
        }),
        None => None,
    };
    let leverantorforslag = leverantor::forslag::Forslag::new(&db, clock.clone())
        .read(user, &id)
        .await
        .map_err(failed)?
        .vantar
        .len();
    let leverantorer = Leverantorer::new(&db, clock)
        .list(user, &id, &leverantor::Filter::default())
        .await
        .map_err(failed)?;
    let just_registered = notice_id().as_deref() == Some(id.as_str());
    if just_registered {
        set_cookie(&notice_cookie(None, secure()));
    }
    Ok(Some(OrganisationView {
        id: organisation.id.to_string(),
        name: organisation.name,
        organisationsnummer: organisation.organisationsnummer.to_string(),
        registered_at: time::to_minute(organisation.registered_at),
        registered_by: organisation.registered_by_name,
        just_registered,
        kontoplan,
        leverantorer: LeverantorerKort {
            antal: leverantorer.totalt,
            inaktiva: leverantorer.inaktiva,
            forslag: leverantorforslag,
        },
    }))
}

pub async fn register_organisation(
    organisationsnummer: String,
    namn: String,
) -> Result<Registration, ServerFnError> {
    let user = user()?;
    let db = expect_context::<Database>();
    match register(&db, user, &organisationsnummer, &namn).await {
        Outcome::Registered(id) => {
            set_cookie(&notice_cookie(Some(&id), secure()));
            Ok(Registration::Registered { id: id.to_string() })
        }
        Outcome::Invalid(errors) => Ok(Registration::Invalid(errors)),
        Outcome::Failed => Err(Problem::Failed.into_error()),
    }
}
