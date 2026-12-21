//! Inloggning och registrering i webbläsaren, från första anropet till svaret som sidan visar.

use leptos::prelude::ServerFnError;

use super::{
    Problem, RegisteredView, RegistrationStart, browser, finish_login, finish_registration,
    messages::{Field, Notice, Place, dialog_notice, field_error, problem_notice},
    start_login,
};

/// Varför en registrering inte blev av.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Ett fel som står under ett fält.
    Field(Field, &'static str),
    /// Ett meddelande i kortet.
    Notice(Notice),
}

impl Failure {
    fn from_server(place: Place, error: &ServerFnError) -> Self {
        let problem = Problem::of(error);
        match field_error(problem) {
            Some((field, text)) => Self::Field(field, text),
            None => Self::Notice(problem_notice(place, problem)),
        }
    }
}

/// Loggar in och svarar med sökvägen att gå till.
pub async fn log_in(persistent: bool, next: String) -> Result<String, Notice> {
    let started = start_login()
        .await
        .map_err(|error| problem_notice(Place::Login, Problem::of(&error)))?;
    let credential = browser::get(started.challenge)
        .await
        .map_err(|error| dialog_notice(Place::Login, &error))?;
    finish_login(started.ceremony, credential, persistent, next)
        .await
        .map_err(|error| problem_notice(Place::Login, Problem::of(&error)))
}

/// Skapar en passkey för en påbörjad registrering och sparar den.
pub async fn register(
    place: Place,
    started: Result<RegistrationStart, ServerFnError>,
) -> Result<RegisteredView, Failure> {
    let started = started.map_err(|error| Failure::from_server(place, &error))?;
    let credential = browser::create(started.challenge)
        .await
        .map_err(|error| Failure::Notice(dialog_notice(place, &error)))?;
    finish_registration(started.ceremony, credential)
        .await
        .map_err(|error| Failure::from_server(place, &error))
}
