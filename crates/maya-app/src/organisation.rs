//! Företagen i webben: formulärets fält, fel och värden.

use serde::{Deserialize, Serialize};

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

/// Fälten som är tomma, tills kärnan kontrollerar resten.
pub fn empty_fields(organisationsnummer: &str, namn: &str) -> FormErrors {
    FormErrors {
        number: organisationsnummer
            .trim()
            .is_empty()
            .then_some(NumberError::Missing),
        name: namn.trim().is_empty().then_some(NameError::Missing),
    }
}
