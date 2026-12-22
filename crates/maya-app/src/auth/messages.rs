//! Texterna som sidorna visar när något händer i inloggningen (krav W9, W12, W13, W15 och W16).

use super::Problem;

/// Texten i knappen medan passkey-dialogen är öppen (krav W15).
pub const WAITING: &str = "Väntar på passkey …";
/// Texten i "Fortsätt" medan koden kontrolleras (krav W15).
pub const CHECKING: &str = "Kontrollerar koden …";

/// Servern gick inte att nå (krav W16 och W33).
pub const UNREACHABLE: &str =
    "Det gick inte att nå servern. Kontrollera att Maya är igång och försök igen.";

/// Utan JavaScript (krav W14).
pub const NO_JAVASCRIPT: &str =
    "Passkeys kräver JavaScript. Slå på JavaScript för den här sidan och ladda om.";
/// Webbläsaren saknar WebAuthn (krav W14).
pub const UNSUPPORTED: &str = "Den här webbläsaren kan inte använda passkeys. Byt till en aktuell version av Firefox, Chrome, Edge eller Safari.";

/// Hur passkey-dialogen slutade, när den inte gav någon passkey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogError {
    /// Webbläsaren saknar WebAuthn.
    Unsupported,
    /// Användaren avbröt, eller dialogen stängdes av webbläsaren (`NotAllowedError`).
    Cancelled,
    /// Enheten har redan en av passkeysen i `excludeCredentials` (`InvalidStateError`).
    AlreadyRegistered,
    /// Övriga fel, med webbläsarens namn på felet.
    Other(String),
}

/// Var meddelandet visas. Samma fel kan ha olika text beroende på vad som pågick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Inloggningen på `/logga-in`.
    Login,
    /// Registreringen på `/skapa-konto`, för ett nytt konto eller med en kod för en användare.
    CreateAccount,
    /// "Lägg till passkey" på `/konto`.
    Account,
    /// "Ge tillgång med passkey" på `/oauth/authorize`.
    Grant,
}

/// Ett meddelande i kortet, `.m-notice` eller `.m-notice--danger`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub danger: bool,
}

impl Notice {
    pub fn neutral(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            danger: false,
        }
    }

    pub fn danger(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            danger: true,
        }
    }
}

/// Fältet som ett fel hör till på `/skapa-konto`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Code,
    Name,
    Email,
}

const NOT_CREATED: &str = "Det gick inte att skapa en passkey på den här enheten. Försök igen eller använd en annan enhet.";
/// Specen har ingen text för övriga fel vid inloggning, så den här följer mönstret i W16.
const NOT_LOGGED_IN: &str =
    "Det gick inte att logga in med passkeyn. Försök igen eller använd en annan passkey.";

/// Specen har ingen text för övriga fel när tillgången bekräftas, så den här följer W16.
const NOT_GRANTED: &str =
    "Det gick inte att ge tillgång med passkeyn. Försök igen eller använd en annan passkey.";
/// Begäran gick inte igenom kontrollen en andra gång (krav O10). Specen har ingen text för det.
const REQUEST_INVALID: &str =
    "Begäran från programmet gäller inte längre. Starta anslutningen på nytt från programmet.";

/// Meddelandet när passkey-dialogen inte gav någon passkey.
pub fn dialog_notice(place: Place, error: &DialogError) -> Notice {
    match (place, error) {
        (_, DialogError::Unsupported) => Notice::danger(UNSUPPORTED),
        (Place::Login, DialogError::Cancelled) => {
            Notice::neutral("Inloggningen avbröts. Inget har ändrats – försök igen när du vill.")
        }
        (Place::CreateAccount, DialogError::Cancelled) => Notice::neutral(
            "Registreringen avbröts. Inget konto har skapats och koden gäller fortfarande.",
        ),
        (Place::Account, DialogError::Cancelled) => Notice::neutral("Ingen passkey lades till."),
        (Place::Grant, DialogError::Cancelled) => {
            Notice::neutral("Ingen tillgång gavs. Inget har ändrats – försök igen när du vill.")
        }
        (_, DialogError::AlreadyRegistered) => Notice::neutral(
            "Den här enheten har redan en passkey för kontot. Välj en annan enhet eller en säkerhetsnyckel.",
        ),
        (Place::Login, DialogError::Other(_)) => Notice::danger(NOT_LOGGED_IN),
        (Place::Grant, DialogError::Other(_)) => Notice::danger(NOT_GRANTED),
        (_, DialogError::Other(_)) => Notice::danger(NOT_CREATED),
    }
}

/// Meddelandet för ett fel från servern som inte hör till ett fält.
pub fn problem_notice(place: Place, problem: Problem) -> Notice {
    match problem {
        Problem::Unreachable => Notice::danger(UNREACHABLE),
        Problem::Expired => Notice::neutral("Det tog för lång tid. Försök igen."),
        Problem::UnknownPasskey => Notice::danger(
            "Den här passkeyn hör inte till något konto i Maya. Den kan vara borttagen. Välj en annan passkey, eller använd en engångskod.",
        ),
        Problem::PossiblyCopied => Notice::danger(
            "Inloggningen stoppades eftersom passkeyn kan vara kopierad. Logga in med en annan passkey, eller be den som kör Maya om en engångskod.",
        ),
        Problem::InvalidRequest => Notice::danger(REQUEST_INVALID),
        // Fälten har egna fel. Kommer ett ändå hit visas texten i kortet.
        _ => match field_error(problem) {
            Some((_, text)) => Notice::danger(text),
            None if place == Place::Login => Notice::danger(NOT_LOGGED_IN),
            None if place == Place::Grant => Notice::danger(NOT_GRANTED),
            None => Notice::danger(NOT_CREATED),
        },
    }
}

/// Felet under ett fält, om problemet hör till ett (krav W12).
pub fn field_error(problem: Problem) -> Option<(Field, &'static str)> {
    Some(match problem {
        Problem::CodeMissing => (Field::Code, "Skriv engångskoden."),
        Problem::CodeInvalid => (
            Field::Code,
            "Koden gäller inte. Den kan vara använd, för gammal eller felskriven. Be den som kör Maya om en ny.",
        ),
        Problem::CodeLocked => (
            Field::Code,
            "För många felaktiga koder. Försök igen om 15 minuter.",
        ),
        Problem::NameMissing => (Field::Name, "Skriv ditt namn."),
        Problem::NameTooLong => (Field::Name, "Namnet får ha högst 100 tecken."),
        Problem::EmailInvalid => (
            Field::Email,
            "Skriv en e-postadress, till exempel anna@example.se.",
        ),
        Problem::EmailTaken => (
            Field::Email,
            "Det finns redan ett konto med den e-postadressen.",
        ),
        _ => return None,
    })
}

/// Meddelandet på `/konto` efter en registrering (krav W13 och W21).
pub fn registered_notice(passkey_name: &str, new_account: bool, with_code: bool) -> Notice {
    if new_account {
        Notice::neutral(
            "Kontot är skapat och du är inloggad. Lägg till en passkey på en enhet till, så kommer du in även om den här försvinner.",
        )
    } else if with_code {
        Notice::neutral(format!(
            "Passkeyn {passkey_name} är tillagd och du är inloggad."
        ))
    } else {
        Notice::neutral(format!("Passkeyn {passkey_name} är tillagd."))
    }
}

/// Meddelandet efter att en passkey har tagits bort (krav W22 och W49).
pub fn removed_notice(passkey_name: &str, disconnected: u64) -> Notice {
    match disconnected {
        0 => Notice::neutral(format!("Passkeyn {passkey_name} är borttagen.")),
        1 => Notice::neutral(format!(
            "Passkeyn {passkey_name} är borttagen. 1 AI-klient kopplades från."
        )),
        n => Notice::neutral(format!(
            "Passkeyn {passkey_name} är borttagen. {n} AI-klienter kopplades från."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_for_the_dialog() {
        assert_eq!(
            dialog_notice(Place::Login, &DialogError::Cancelled),
            Notice::neutral("Inloggningen avbröts. Inget har ändrats – försök igen när du vill.")
        );
        assert_eq!(
            dialog_notice(Place::CreateAccount, &DialogError::Cancelled),
            Notice::neutral(
                "Registreringen avbröts. Inget konto har skapats och koden gäller fortfarande."
            )
        );
        assert_eq!(
            dialog_notice(Place::Account, &DialogError::Cancelled),
            Notice::neutral("Ingen passkey lades till.")
        );
        for place in [Place::CreateAccount, Place::Account] {
            assert_eq!(
                dialog_notice(place, &DialogError::AlreadyRegistered),
                Notice::neutral(
                    "Den här enheten har redan en passkey för kontot. Välj en annan enhet eller en säkerhetsnyckel."
                )
            );
            assert_eq!(
                dialog_notice(place, &DialogError::Other("UnknownError".into())),
                Notice::danger(
                    "Det gick inte att skapa en passkey på den här enheten. Försök igen eller använd en annan enhet."
                )
            );
        }
        assert_eq!(
            dialog_notice(Place::Login, &DialogError::Unsupported),
            Notice::danger(UNSUPPORTED)
        );
    }

    #[test]
    fn messages_for_the_server() {
        assert_eq!(
            problem_notice(Place::Login, Problem::UnknownPasskey),
            Notice::danger(
                "Den här passkeyn hör inte till något konto i Maya. Den kan vara borttagen. Välj en annan passkey, eller använd en engångskod."
            )
        );
        for place in [Place::Login, Place::CreateAccount, Place::Account] {
            assert_eq!(
                problem_notice(place, Problem::Unreachable),
                Notice::danger(
                    "Det gick inte att nå servern. Kontrollera att Maya är igång och försök igen."
                )
            );
            assert_eq!(
                problem_notice(place, Problem::Expired),
                Notice::neutral("Det tog för lång tid. Försök igen.")
            );
        }
        assert_eq!(
            problem_notice(Place::Login, Problem::PossiblyCopied),
            Notice::danger(
                "Inloggningen stoppades eftersom passkeyn kan vara kopierad. Logga in med en annan passkey, eller be den som kör Maya om en engångskod."
            )
        );
        assert_eq!(
            problem_notice(Place::CreateAccount, Problem::Failed),
            Notice::danger(
                "Det gick inte att skapa en passkey på den här enheten. Försök igen eller använd en annan enhet."
            )
        );
        assert!(problem_notice(Place::Login, Problem::Failed).danger);
    }

    #[test]
    fn messages_for_the_fields() {
        let cases = [
            (Problem::CodeMissing, Field::Code, "Skriv engångskoden."),
            (
                Problem::CodeInvalid,
                Field::Code,
                "Koden gäller inte. Den kan vara använd, för gammal eller felskriven. Be den som kör Maya om en ny.",
            ),
            (
                Problem::CodeLocked,
                Field::Code,
                "För många felaktiga koder. Försök igen om 15 minuter.",
            ),
            (Problem::NameMissing, Field::Name, "Skriv ditt namn."),
            (
                Problem::NameTooLong,
                Field::Name,
                "Namnet får ha högst 100 tecken.",
            ),
            (
                Problem::EmailInvalid,
                Field::Email,
                "Skriv en e-postadress, till exempel anna@example.se.",
            ),
            (
                Problem::EmailTaken,
                Field::Email,
                "Det finns redan ett konto med den e-postadressen.",
            ),
        ];
        for (problem, field, text) in cases {
            assert_eq!(field_error(problem), Some((field, text)), "{problem:?}");
        }
        assert_eq!(field_error(Problem::Expired), None);
    }

    #[test]
    fn messages_after_registration() {
        assert_eq!(
            registered_notice("Firefox på Linux", true, true),
            Notice::neutral(
                "Kontot är skapat och du är inloggad. Lägg till en passkey på en enhet till, så kommer du in även om den här försvinner."
            )
        );
        assert_eq!(
            registered_notice("Firefox på Linux 2", false, true),
            Notice::neutral("Passkeyn Firefox på Linux 2 är tillagd och du är inloggad.")
        );
        assert_eq!(
            registered_notice("Firefox på Linux 2", false, false),
            Notice::neutral("Passkeyn Firefox på Linux 2 är tillagd.")
        );
    }

    #[test]
    fn messages_in_the_buttons() {
        assert_eq!(WAITING, "Väntar på passkey …");
        assert_eq!(CHECKING, "Kontrollerar koden …");
    }
}
