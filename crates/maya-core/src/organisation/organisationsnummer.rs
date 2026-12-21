//! Organisationsnummer: inläsning, kontroll och visning (krav N1–N4).

use std::fmt;

/// Ett organisationsnummer med tio siffror, där tredje siffran är minst 2 och den sista
/// stämmer med Luhn-algoritmen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Organisationsnummer(String);

/// Varför ett organisationsnummer inte godtas. Kontrollerna görs i den här ordningen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberError {
    Missing,
    /// Andra tecken än siffror, mellanslag och bindestreck, fel antal siffror eller tolv
    /// siffror med ett annat prefix än 16, 19 och 20.
    Length,
    /// Tredje siffran är 0 eller 1, eller tolv siffror som börjar med 19 eller 20 (krav N2).
    Personnummer,
    CheckDigit,
}

impl Organisationsnummer {
    /// Läser numret som användaren skrev det (krav N3).
    pub fn parse(input: &str) -> Result<Self, NumberError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(NumberError::Missing);
        }
        let digits: String = input.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(NumberError::Length);
        }
        // Skatteverket skriver juridiska personer med sekelsiffrorna 16 och personer med 19
        // och 20 (krav N3).
        let digits = match (digits.len(), digits.get(..2)) {
            (10, _) => digits,
            (12, Some("16")) => digits[2..].to_owned(),
            (12, Some("19" | "20")) => return Err(NumberError::Personnummer),
            _ => return Err(NumberError::Length),
        };
        if digits.as_bytes()[2] < b'2' {
            return Err(NumberError::Personnummer);
        }
        if !luhn(&digits) {
            return Err(NumberError::CheckDigit);
        }
        Ok(Self(digits))
    }

    /// Ett nummer från databasen, som redan är kontrollerat.
    pub(crate) fn from_stored(digits: String) -> Self {
        Self(digits)
    }

    /// De tio siffrorna, som de sparas (krav N4).
    pub fn digits(&self) -> &str {
        &self.0
    }
}

/// Luhn-algoritmen över alla siffror, med kontrollsiffran sist (krav N1 och risk R2).
fn luhn(digits: &str) -> bool {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(index, byte)| {
            let digit = u32::from(byte - b'0');
            if index % 2 == 1 {
                let doubled = digit * 2;
                doubled / 10 + doubled % 10
            } else {
                digit
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

/// Som `556677-8899` (krav N4).
impl fmt::Display for Organisationsnummer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", &self.0[..6], &self.0[6..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid() {
        for input in [
            "556677-8899",
            "5566778899",
            "556677 8899",
            " 556677-8899 ",
            "16 5566778899",
            "165566778899",
            "16556677-8899",
        ] {
            let number = Organisationsnummer::parse(input).unwrap();
            assert_eq!(number.digits(), "5566778899", "{input:?}");
            assert_eq!(number.to_string(), "556677-8899", "{input:?}");
        }
        // Nummer ur källorna i risk R2: Skatteverkets exempel, Skatteverket och Stockholms
        // stad, och två föreningar som andra källor använder som exempel.
        for (input, digits) in [
            ("556000-0100", "5560000100"),
            ("202100-5489", "2021005489"),
            ("212000-0142", "2120000142"),
            ("802479-1231", "8024791231"),
        ] {
            assert_eq!(
                Organisationsnummer::parse(input).unwrap().digits(),
                digits,
                "{input}"
            );
        }
    }

    #[test]
    fn invalid() {
        for (input, expected) in [
            ("", NumberError::Missing),
            ("   ", NumberError::Missing),
            ("556677-889", NumberError::Length),
            ("556677-88990", NumberError::Length),
            ("55667a-8899", NumberError::Length),
            ("556677_8899", NumberError::Length),
            ("175566778899", NumberError::Length),
            ("16556677889", NumberError::Length),
            ("556677-8898", NumberError::CheckDigit),
            ("556677-8988", NumberError::CheckDigit),
            ("811218-9876", NumberError::Personnummer),
            // Har både tredje siffran 1 och fel kontrollsiffra. Personnumret kontrolleras först.
            ("811218-9875", NumberError::Personnummer),
            ("191212121212", NumberError::Personnummer),
            ("201212121212", NumberError::Personnummer),
            ("16 8112189876", NumberError::Personnummer),
        ] {
            assert_eq!(
                Organisationsnummer::parse(input),
                Err(expected),
                "{input:?}"
            );
        }
    }
}
