//! Serverdelen av räkenskapsårens server functions, och det första året, som formuläret utan
//! JavaScript i maya-server också använder.

use http::{HeaderValue, header, request::Parts};
use jiff::civil::Date;
use leptos::prelude::*;
use leptos_axum::ResponseOptions;
use maya_core::{
    Database,
    auth::{Auth, Url, UserId},
    organisation::OrganisationId,
    rakenskapsar::{
        self as core, Error, ForstaAr, Lage, NastaError, Oversikt, Rakenskapsar, StangError,
    },
};
use tracing::error;

use super::{
    Change, CloseButton, EndError, FirstYear, NewYearPage, NewYearView, NextYear, RakenskapsarView,
    StartError, YearErrors, YearInput, YearView,
};
use crate::{
    auth::{Problem, current_session},
    time,
};

/// Cookien som säger att det första året just har lagts till, med företagets id (krav W69).
/// Den läses och tas bort när kortet hämtas, så att beskedet bara visas en gång.
pub const NOTICE_COOKIE: &str = "maya_rakenskapsar";
/// Cookien gäller en minut, tiden det tar att komma fram till företagets sida.
const NOTICE_MAX_AGE: u32 = 60;

/// Hur det första året gick.
#[derive(Debug)]
pub enum FirstOutcome {
    Added(OrganisationId),
    Invalid(YearErrors),
    /// Företaget har redan ett år (krav S24 och S25).
    HasYear(OrganisationId),
    /// Företaget finns inte eller är inte användarens.
    NotFound,
    /// Något annat än fälten. Orsaken står i serverns logg.
    Failed,
}

/// Lägger till det första året åt användaren. Samma för server function och för formuläret
/// utan JavaScript.
pub async fn add_first(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    input: &YearInput,
) -> FirstOutcome {
    let Some(id) = OrganisationId::parse(id) else {
        return FirstOutcome::NotFound;
    };
    let svar = match input.svar.as_str() {
        "ja" => Some(true),
        "nej" => Some(false),
        _ => None,
    };
    let forsta = ForstaAr {
        form: input.foretagsform.clone(),
        svar,
        forsta: input.forsta,
        start: input.start.clone(),
        slut: input.slut.clone(),
    };
    match service(db, auth).add_first(user, &id, &forsta).await {
        Ok(_) => FirstOutcome::Added(id),
        Err(Error::Fields(errors)) => FirstOutcome::Invalid(year_errors(errors)),
        Err(Error::AlreadyHasYear) => FirstOutcome::HasYear(id),
        Err(Error::NotFound) => FirstOutcome::NotFound,
        Err(other) => {
            error!(
                user_id = user.0,
                organisation_id = %id,
                "räkenskapsåret gick inte att lägga till: {other}"
            );
            FirstOutcome::Failed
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

fn service(db: &Database, auth: &Auth) -> Rakenskapsar {
    Rakenskapsar::new(db, auth.clock().clone())
}

fn service_in_context() -> Rakenskapsar {
    service(&expect_context::<Database>(), &expect_context::<Auth>())
}

fn year_errors(errors: core::ForstaArErrors) -> YearErrors {
    YearErrors {
        form: errors.form,
        svar: errors.svar,
        start: errors.period.start.map(|error| match error {
            core::StartError::Missing => StartError::Missing,
            core::StartError::Format => StartError::Format,
            core::StartError::NotFirstOfMonth => StartError::NotFirstOfMonth,
            core::StartError::OutOfRange { latest } => StartError::OutOfRange {
                latest: latest.to_string(),
            },
        }),
        slut: errors.period.slut.map(|error| match error {
            core::EndError::Missing => EndError::Missing,
            core::EndError::Format => EndError::Format,
            core::EndError::NotLastOfMonth => EndError::NotLastOfMonth,
            core::EndError::NotAfterStart => EndError::NotAfterStart,
            core::EndError::TooLong => EndError::TooLong,
            core::EndError::NotTwelveMonths => EndError::NotTwelveMonths,
            core::EndError::NotDecember => EndError::NotDecember,
        }),
    }
}

fn user() -> Result<UserId, ServerFnError> {
    // Grinden släpper inte igenom anrop till /api/ utan session, så det här händer inte.
    current_session()
        .map(|session| session.user.id)
        .ok_or_else(|| Problem::Failed.into_error())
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

/// Kortet och raderna i Företagsuppgifter (krav W56–W58 och W69).
pub fn view(oversikt: &Oversikt, just_added: bool) -> RakenskapsarView {
    let years = oversikt
        .ar
        .iter()
        .map(|ar| {
            let mut comments = Vec::new();
            if ar.stangt.is_none() {
                comments.push(
                    match ar.lage(oversikt.today) {
                        Lage::Pagar => "Pågår",
                        Lage::HarTagitSlut => "Har tagit slut",
                        Lage::HarInteBorjat => "Har inte börjat",
                    }
                    .to_owned(),
                );
            }
            if ar.forsta {
                comments.push("Företagets första räkenskapsår".to_owned());
            }
            let close = match oversikt.can_close(ar) {
                Ok(()) => CloseButton::Active,
                Err(StangError::OlderOpen) => CloseButton::Inactive,
                Err(StangError::NotEnded | StangError::AlreadyClosed) => CloseButton::None,
            };
            YearView {
                start: ar.period.start.to_string(),
                period: ar.period.to_string(),
                comments,
                stangt: ar
                    .stangt
                    .as_ref()
                    .map(|stangt| format!("{} av {}", time::to_day(stangt.at), stangt.by_name)),
                close,
                can_remove: oversikt.can_remove(ar),
            }
        })
        .collect();
    let next = match oversikt.nasta() {
        Ok(period) => Some(NextYear::Possible {
            period: period.to_string(),
        }),
        Err(NastaError::NotYet { start }) => Some(NextYear::NotYet {
            start: start.to_string(),
        }),
        Err(NastaError::NoYear) => None,
    };
    RakenskapsarView {
        foretagsform: oversikt
            .foretagsform
            .map_or("Inte angiven", |foretagsform| foretagsform.form.label())
            .to_owned(),
        rakenskapsar: oversikt
            .describe()
            .unwrap_or_else(|| "Inget räkenskapsår än".to_owned()),
        years,
        next,
        just_added: just_added
            .then(|| oversikt.senaste().map(|ar| ar.period.to_string()))
            .flatten(),
    }
}

pub async fn rakenskapsar(id: String) -> Result<Option<RakenskapsarView>, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(None);
    };
    let oversikt = match service_in_context().oversikt(user, &id).await {
        Ok(oversikt) => oversikt,
        Err(Error::NotFound) => return Ok(None),
        Err(other) => return Err(failed(other)),
    };
    let just_added = notice_id().as_deref() == Some(id.as_str());
    if just_added {
        set_cookie(&notice_cookie(None, secure()));
    }
    Ok(Some(view(&oversikt, just_added)))
}

pub async fn new_rakenskapsar(id: String) -> Result<NewYearPage, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(NewYearPage::NotFound);
    };
    let oversikt = match service_in_context().oversikt(user, &id).await {
        Ok(oversikt) => oversikt,
        Err(Error::NotFound) => return Ok(NewYearPage::NotFound),
        Err(other) => return Err(failed(other)),
    };
    if !oversikt.ar.is_empty() {
        return Ok(NewYearPage::HasYear { id: id.to_string() });
    }
    Ok(NewYearPage::Form(NewYearView {
        id: id.to_string(),
        name: oversikt.organisation.name.clone(),
        organisationsnummer: oversikt.organisation.organisationsnummer.to_string(),
        saved_form: oversikt
            .foretagsform
            .map(|foretagsform| foretagsform.form.as_str().to_owned()),
        saved_svar: oversikt
            .foretagsform
            .and_then(|foretagsform| foretagsform.svar),
    }))
}

pub async fn add_first_rakenskapsar(
    id: String,
    input: YearInput,
) -> Result<FirstYear, ServerFnError> {
    let user = user()?;
    let db = expect_context::<Database>();
    let auth = expect_context::<Auth>();
    match add_first(&db, &auth, user, &id, &input).await {
        FirstOutcome::Added(id) => {
            set_cookie(&notice_cookie(Some(&id), secure()));
            Ok(FirstYear::Added { id: id.to_string() })
        }
        FirstOutcome::Invalid(errors) => Ok(FirstYear::Invalid(errors)),
        FirstOutcome::HasYear(id) => Ok(FirstYear::HasYear { id: id.to_string() }),
        FirstOutcome::NotFound | FirstOutcome::Failed => Err(Problem::Failed.into_error()),
    }
}

/// Ett år som webbläsaren pekar ut med sin start. Ett id eller datum som inte går att tolka
/// ger samma svar som ett företag eller år som inte finns.
fn parse(id: &str, start: &str) -> Option<(OrganisationId, Date)> {
    Some((OrganisationId::parse(id)?, start.parse().ok()?))
}

/// Svaret på en ändring i kortet. Reglerna gäller hos servern, och ett avvisat försök betyder
/// att sidan visade något som inte längre stämmer (krav S26 och W65).
fn change(
    user: UserId,
    id: &str,
    result: Result<core::Period, Error>,
) -> Result<Change, ServerFnError> {
    match result {
        Ok(period) => Ok(Change::Done {
            period: period.to_string(),
        }),
        Err(Error::AlreadyExists) => Ok(Change::AlreadyExists),
        Err(
            Error::Changed
            | Error::Nasta(_)
            | Error::Stang(_)
            | Error::NotRemovable
            | Error::AlreadyHasYear
            | Error::Fields(_),
        ) => Ok(Change::Changed),
        // Samma svar för ett okänt företag och för en annan användares (krav Y11).
        Err(Error::NotFound) => Err(Problem::Failed.into_error()),
        Err(other) => {
            error!(user_id = user.0, organisation_id = %id, "räkenskapsåret: {other}");
            Err(Problem::Failed.into_error())
        }
    }
}

pub async fn add_next(id: String, start: String) -> Result<Change, ServerFnError> {
    let user = user()?;
    let Some((organisation, start)) = parse(&id, &start) else {
        return Err(Problem::Failed.into_error());
    };
    let result = service_in_context()
        .add_next(user, &organisation, start)
        .await;
    change(user, &id, result)
}

pub async fn close(id: String, start: String) -> Result<Change, ServerFnError> {
    let user = user()?;
    let Some((organisation, start)) = parse(&id, &start) else {
        return Err(Problem::Failed.into_error());
    };
    let result = service_in_context().close(user, &organisation, start).await;
    change(user, &id, result)
}

pub async fn remove(id: String, start: String) -> Result<Change, ServerFnError> {
    let user = user()?;
    let Some((organisation, start)) = parse(&id, &start) else {
        return Err(Problem::Failed.into_error());
    };
    let result = service_in_context()
        .remove(user, &organisation, start)
        .await;
    change(user, &id, result)
}
