//! Texterna för felen i fälten (krav W91). Webben visar dem vid fältet, och MCP har dem på en rad
//! efter uppgiftens namn (krav M34). Ingen text upprepar det som skrevs.

use super::{
    FieldErrors, MomsregistreringsnummerError, NamnError, OrganisationsnummerError,
    OrganisationsnummerProblem, Sort, TextError, Uppgift,
    betalkonto::{BetalkontoErrors, BicError, ClearingnummerError, NummerError},
    nummer::{GiroError, IbanError, momsprefix},
};

impl Uppgift {
    /// Uppgiftens namn, som fältets rubrik.
    pub fn rubrik(self) -> &'static str {
        match self {
            Self::Namn => "Namn",
            Self::Land => "Land",
            Self::Organisationsnummer => "Organisationsnummer",
            Self::Momsregistreringsnummer => "Momsregistreringsnummer",
            Self::Adress => "Adress",
            Self::Postnummer => "Postnummer",
            Self::Ort => "Ort",
            Self::Epost => "E-postadress",
            Self::Betalningsvillkor => "Betalningsvillkor",
        }
    }
}

impl Sort {
    /// Sortens namn först i en mening eller som rubrik.
    pub fn rubrik(self) -> &'static str {
        match self {
            Self::Bankgiro => "Bankgiro",
            Self::Plusgiro => "Plusgiro",
            Self::Bankkonto => "Bankkonto",
            Self::Iban => "IBAN",
        }
    }
}

impl FieldErrors {
    /// Texten för felet i uppgiften, eller `None` när den inte har något fel. `land` är landskoden
    /// som uppgifterna prövades mot, för momsregistreringsnumret.
    pub fn text(&self, uppgift: Uppgift, land: &str) -> Option<String> {
        let text = match uppgift {
            Uppgift::Namn => match self.namn.as_ref()? {
                NamnError::Missing => "Skriv leverantörens namn.".to_owned(),
                NamnError::TooLong => "Namnet får vara högst 200 tecken.".to_owned(),
                NamnError::Styrtecken => styrtecken("Namnet"),
            },
            Uppgift::Land => {
                self.land?;
                "Välj ett land i listan.".to_owned()
            }
            Uppgift::Organisationsnummer => organisationsnummer(self.organisationsnummer.as_ref()?),
            Uppgift::Momsregistreringsnummer => {
                let prefix = momsprefix(land).join(" eller ");
                match self.momsregistreringsnummer? {
                    MomsregistreringsnummerError::Prefix => {
                        format!("Momsregistreringsnumret ska börja med {prefix}.")
                    }
                    MomsregistreringsnummerError::Svenskt => "Ett svenskt momsregistreringsnummer är SE följt av tolv siffror och slutar på 01.".to_owned(),
                    MomsregistreringsnummerError::CheckDigit => "Momsregistreringsnumret stämmer inte. Kontrollera siffrorna mot fakturan.".to_owned(),
                    MomsregistreringsnummerError::Length => format!(
                        "Momsregistreringsnumret ska ha 2–13 bokstäver och siffror efter {prefix}."
                    ),
                }
            }
            Uppgift::Adress => match self.adress? {
                TextError::TooLong => "Adressen får vara högst 200 tecken.".to_owned(),
                TextError::Styrtecken => {
                    "Adressen får inte ha andra styrtecken än radbrytningar.".to_owned()
                }
            },
            Uppgift::Postnummer => match self.postnummer? {
                TextError::TooLong => "Postnumret får vara högst 20 tecken.".to_owned(),
                TextError::Styrtecken => styrtecken("Postnumret"),
            },
            Uppgift::Ort => match self.ort? {
                TextError::TooLong => "Orten får vara högst 100 tecken.".to_owned(),
                TextError::Styrtecken => styrtecken("Orten"),
            },
            Uppgift::Epost => {
                self.epost?;
                "Skriv en e-postadress, till exempel anna@example.se.".to_owned()
            }
            Uppgift::Betalningsvillkor => {
                self.betalningsvillkor?;
                "Betalningsvillkoret ska vara 0–365 dagar.".to_owned()
            }
        };
        Some(text)
    }
}

fn styrtecken(falt: &str) -> String {
    format!("{falt} får inte ha radbrytningar eller andra styrtecken.")
}

fn organisationsnummer(problem: &OrganisationsnummerProblem) -> String {
    match problem {
        OrganisationsnummerProblem::Invalid(error) => match error {
            OrganisationsnummerError::Length => {
                "Organisationsnumret ska ha tio siffror.".to_owned()
            }
            OrganisationsnummerError::CheckDigit => {
                "Organisationsnumret stämmer inte. Kontrollera siffrorna mot fakturan.".to_owned()
            }
            OrganisationsnummerError::TooLong => {
                "Organisationsnumret får vara högst 30 tecken.".to_owned()
            }
            OrganisationsnummerError::Styrtecken => styrtecken("Organisationsnumret"),
        },
        OrganisationsnummerProblem::Exists { namn, aktiv, .. } => {
            let inaktiv = if *aktiv { "" } else { " och är inaktiv" };
            format!("{namn} har redan det organisationsnumret{inaktiv}.")
        }
    }
}

impl BetalkontoErrors {
    pub fn sort_text(&self) -> Option<&'static str> {
        self.sort_missing.then_some("Välj sort för betalkontot.")
    }

    pub fn nummer_text(&self) -> Option<&'static str> {
        Some(match self.nummer? {
            NummerError::Missing => "Skriv numret.",
            NummerError::Bankgiro(GiroError::Length) => {
                "Bankgironumret ska ha sju eller åtta siffror."
            }
            NummerError::Bankgiro(GiroError::CheckDigit) => {
                "Bankgironumret stämmer inte. Kontrollera siffrorna mot fakturan."
            }
            NummerError::Plusgiro(GiroError::Length) => {
                "Plusgironumret ska ha två till åtta siffror."
            }
            NummerError::Plusgiro(GiroError::CheckDigit) => {
                "Plusgironumret stämmer inte. Kontrollera siffrorna mot fakturan."
            }
            NummerError::Bankkonto => "Bankkontonumret ska ha 2–10 siffror.",
            NummerError::Iban(IbanError::Format) => {
                "IBAN ska börja med två bokstäver och ha högst 34 tecken."
            }
            NummerError::Iban(IbanError::Svenskt) => "Ett svenskt IBAN har 24 tecken.",
            NummerError::Iban(IbanError::CheckDigit) => {
                "IBAN stämmer inte. Kontrollera siffrorna mot fakturan."
            }
            NummerError::Exists => "Leverantören har redan det betalkontot.",
        })
    }

    pub fn clearingnummer_text(&self) -> Option<&'static str> {
        Some(match self.clearingnummer? {
            ClearingnummerError::Missing => "Skriv clearingnumret.",
            ClearingnummerError::Length => {
                "Clearingnumret ska ha fyra siffror, eller fem om det börjar på 8."
            }
            ClearingnummerError::OnlyBankkonto => "Clearingnummer hör bara till bankkonto.",
        })
    }

    pub fn bic_text(&self) -> Option<&'static str> {
        Some(match self.bic? {
            BicError::Length => "BIC ska ha 8 eller 11 bokstäver och siffror.",
            BicError::OnlyIban => "BIC hör bara till IBAN.",
        })
    }

    /// Alla fel i fältens ordning.
    pub fn texter(&self) -> impl Iterator<Item = &'static str> {
        [
            self.sort_text(),
            self.nummer_text(),
            self.clearingnummer_text(),
            self.bic_text(),
        ]
        .into_iter()
        .flatten()
    }
}
