//! Företagen i webben: formulärets fält, fel och värden, och server functions för listan,
//! företagets sida och registreringen.

use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use crate::leverantor::LeverantorerKort;

#[cfg(feature = "ssr")]
mod server;
#[cfg(feature = "ssr")]
pub use server::{NOTICE_COOKIE, Outcome, notice_cookie, register};

/// Fältens namn i formuläret, som också är nycklarna i ett POST utan JavaScript.
pub const NUMBER_FIELD: &str = "organisationsnummer";
pub const NAME_FIELD: &str = "namn";

/// Fel under Organisationsnummer (krav W31 och W32).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NumberError {
    Missing,
    /// Fel antal siffror, eller andra tecken än siffror, mellanslag och bindestreck.
    Length,
    CheckDigit,
    Personnummer,
    /// Redan registrerat, och användaren är kopplad till företaget.
    Taken {
        id: String,
        name: String,
    },
    /// Redan registrerat av en annan användare. Namnet visas aldrig.
    TakenByOther,
}

impl NumberError {
    pub fn text(&self) -> &'static str {
        match self {
            Self::Missing => "Skriv organisationsnumret.",
            Self::Length => "Organisationsnumret ska ha tio siffror, till exempel 556677-8899.",
            Self::CheckDigit => {
                "Organisationsnumret stämmer inte. Kontrollera siffrorna, någon är fel eller har bytt plats."
            }
            Self::Personnummer => {
                "Numret ser ut som ett personnummer. Enskild firma går inte att registrera i Maya än."
            }
            Self::Taken { .. } => "Organisationsnumret är redan registrerat i Maya.",
            Self::TakenByOther => {
                "Organisationsnumret är redan registrerat i Maya av en annan användare. Det går inte att få tillgång till ett företag som någon annan har registrerat än."
            }
        }
    }
}

/// Fel under Namn (krav W31).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NameError {
    Missing,
    TooLong,
}

impl NameError {
    pub fn text(self) -> &'static str {
        match self {
            Self::Missing => "Skriv företagets namn.",
            Self::TooLong => "Namnet får ha högst 200 tecken.",
        }
    }
}

/// Felen i formuläret. Alla fält kontrolleras på en gång (krav W31).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormErrors {
    pub number: Option<NumberError>,
    pub name: Option<NameError>,
}

impl FormErrors {
    pub fn is_empty(&self) -> bool {
        self.number.is_none() && self.name.is_none()
    }

    /// Det första fältet med fel, som får fokus.
    pub fn first_field(&self) -> Option<&'static str> {
        if self.number.is_some() {
            Some(NUMBER_FIELD)
        } else if self.name.is_some() {
            Some(NAME_FIELD)
        } else {
            None
        }
    }
}

/// Ett formulär som skickades utan JavaScript och kom tillbaka med fel (krav W34). Servern
/// lägger det i Leptos context, och sidan tar med det i datan för hydrering.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedForm {
    pub organisationsnummer: String,
    pub namn: String,
    pub errors: FormErrors,
    /// Registreringen misslyckades av ett annat skäl än fälten.
    pub failed: bool,
}

/// Formuläret som servern fick, om sidan renderas som svar på ett POST.
pub fn posted_form() -> Option<PostedForm> {
    #[cfg(feature = "ssr")]
    {
        leptos::prelude::use_context::<PostedForm>()
    }
    #[cfg(not(feature = "ssr"))]
    {
        None
    }
}

/// Ett företag i listan på `/foretag` (krav W27).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrganisationRow {
    pub id: String,
    pub name: String,
    /// Som `556677-8899`.
    pub organisationsnummer: String,
    /// Dagen i svensk tid, som `2026-12-21`.
    pub registered_on: String,
}

/// Företagets sida (krav W36).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrganisationView {
    pub id: String,
    pub name: String,
    pub organisationsnummer: String,
    /// I svensk tid, som `2026-12-21 14:32`.
    pub registered_at: String,
    pub registered_by: String,
    /// Företaget registrerades just nu, och sidan visar beskedet (krav W35).
    pub just_registered: bool,
    /// Kontoplanens antal just nu, `None` utan kontoplan (krav W70).
    pub kontoplan: Option<KontoplanKort>,
    /// Leverantörernas antal just nu (krav W86).
    pub leverantorer: LeverantorerKort,
}

/// Kortet "Kontoplan" på företagets sida (krav W70).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KontoplanKort {
    pub konton: usize,
    pub inaktiva: usize,
    /// Förslagen som väntar på godkännande.
    pub forslag: usize,
}

/// Svaret på en registrering med JavaScript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Registration {
    Registered { id: String },
    Invalid(FormErrors),
}

/// Användarens företag, sorterade efter namn.
#[server(prefix = "/api", endpoint = "organisations", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn organisations() -> Result<Vec<OrganisationRow>, ServerFnError> {
    server::organisations().await
}

/// Ett företag som användaren är kopplad till. `None` om det inte finns, inte är användarens
/// eller om `id` inte är ett NanoID, så att de tre fallen ser likadana ut (krav S17).
#[server(prefix = "/api", endpoint = "organisation", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn organisation(id: String) -> Result<Option<OrganisationView>, ServerFnError> {
    server::organisation(id).await
}

/// Registrerar ett företag från formuläret med JavaScript.
#[server(prefix = "/api", endpoint = "register_organisation", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn register_organisation(
    organisationsnummer: String,
    namn: String,
) -> Result<Registration, ServerFnError> {
    server::register_organisation(organisationsnummer, namn).await
}
