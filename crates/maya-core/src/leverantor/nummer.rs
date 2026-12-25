//! Numren på en leverantör och dess betalkonton: inläsning, kontroll och visning (krav V6–V13).
//!
//! Kontrollerna säger att ett nummer är rätt skrivet, inte att det finns eller hör till
//! leverantören. Funktionerna `parse_…` tar emot det som användaren eller en AI-klient skrev och
//! svarar med det som sparas, utan skiljetecken. `format_…` tar det sparade och svarar med det som
//! visas.

use crate::luhn::luhn;

/// Landskoden för Sverige, där organisationsnumret och momsregistreringsnumret prövas mer.
pub const SVERIGE: &str = "SE";
/// Det längsta organisationsnumret i ett annat land (krav V7).
pub const ORGANISATIONSNUMMER_MAX: usize = 30;

/// Varför ett organisationsnummer inte godtas (krav V6 och V7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrganisationsnummerError {
    /// I Sverige: inte tio siffror, eller tolv som börjar på 16, 19 eller 20.
    Length,
    /// I Sverige: fel kontrollsiffra.
    CheckDigit,
    /// I ett annat land: över 30 tecken.
    TooLong,
    /// I ett annat land: radbrytningar eller andra styrtecken.
    Styrtecken,
}

/// Varför ett momsregistreringsnummer inte godtas (krav V9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MomsregistreringsnummerError {
    /// Börjar inte med någon av bokstäverna i `momsprefix`.
    Prefix,
    /// Ett svenskt nummer som inte är SE, tolv siffror och 01 sist.
    Svenskt,
    /// De tio första siffrorna i ett svenskt nummer har fel kontrollsiffra.
    CheckDigit,
    /// I ett annat land: inte 2–13 bokstäver och siffror efter landskoden.
    Length,
}

/// Varför ett bankgironummer eller plusgironummer inte godtas (krav V10 och V11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiroError {
    /// Fel antal siffror eller andra tecken.
    Length,
    CheckDigit,
}

/// Varför ett IBAN inte godtas (krav V13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IbanError {
    /// Inte två bokstäver, två kontrollsiffror och 1–30 bokstäver och siffror.
    Format,
    /// Ett svenskt IBAN som inte har 24 tecken.
    Svenskt,
    /// Kontrollsiffrorna stämmer inte med mod 97.
    CheckDigit,
}

/// Clearingnumret, bankkontonumret eller BIC har fel längd eller andra tecken än de får ha (krav
/// V12 och V13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LengthError;

/// Organisationsnumret för en leverantör i `land`, eller `None` när inget är ifyllt.
///
/// I Sverige sparas tio siffror, och ett personnummer eller samordningsnummer godtas (krav V6). I
/// andra länder sparas det som skrevs, utan blanksteg runt om och med bindestreck i stället för
/// tankstreck (krav V7).
pub fn parse_organisationsnummer(
    land: &str,
    input: &str,
) -> Result<Option<String>, OrganisationsnummerError> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    if land != SVERIGE {
        if input.chars().count() > ORGANISATIONSNUMMER_MAX {
            return Err(OrganisationsnummerError::TooLong);
        }
        if input
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return Err(OrganisationsnummerError::Styrtecken);
        }
        return Ok(Some(input.chars().map(bindestreck).collect()));
    }
    let digits = parse_digits(input).ok_or(OrganisationsnummerError::Length)?;
    let digits = match (digits.len(), digits.get(..2)) {
        (10, _) => digits,
        (12, Some("16" | "19" | "20")) => digits[2..].to_owned(),
        _ => return Err(OrganisationsnummerError::Length),
    };
    if !luhn(&digits) {
        return Err(OrganisationsnummerError::CheckDigit);
    }
    Ok(Some(digits))
}

/// Organisationsnumret som det visas: `556677-8899` i Sverige, annars som det är sparat.
pub fn format_organisationsnummer(land: &str, nummer: &str) -> String {
    match (land, nummer.split_at_checked(6)) {
        (SVERIGE, Some((first, last))) => format!("{first}-{last}"),
        _ => nummer.to_owned(),
    }
}

/// Om tio siffror är ett personnummer eller samordningsnummer: tredje siffran är 0 eller 1 (krav
/// V6, som N2 i spec 003).
pub fn is_personnummer(digits: &str) -> bool {
    digits.len() == 10
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && matches!(digits.as_bytes()[2], b'0' | b'1')
}

/// Det som ett momsregistreringsnummer i `land` kan börja med: landskoden, utom för Grekland och
/// Storbritannien med Nordirland (krav V9).
pub fn momsprefix(land: &str) -> Vec<&str> {
    match land {
        "GR" => vec!["EL"],
        "GB" => vec!["GB", "XI"],
        _ => vec![land],
    }
}

/// Momsregistreringsnumret för en leverantör i `land`, eller `None` när inget är ifyllt (krav V9).
/// Det sparas med versaler utan blanksteg, punkter och bindestreck.
pub fn parse_momsregistreringsnummer(
    land: &str,
    input: &str,
) -> Result<Option<String>, MomsregistreringsnummerError> {
    let nummer: String = without_separators(input)
        .chars()
        .filter(|c| *c != '.')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if nummer.is_empty() {
        return Ok(None);
    }
    let rest = momsprefix(land)
        .into_iter()
        .find_map(|prefix| nummer.strip_prefix(prefix))
        .ok_or(MomsregistreringsnummerError::Prefix)?;
    if land == SVERIGE {
        if rest.len() != 12 || !is_digits(rest) || !rest.ends_with("01") {
            return Err(MomsregistreringsnummerError::Svenskt);
        }
        if !luhn(&rest[..10]) {
            return Err(MomsregistreringsnummerError::CheckDigit);
        }
    } else if !(2..=13).contains(&rest.len()) || !is_alphanumeric(rest) {
        return Err(MomsregistreringsnummerError::Length);
    }
    Ok(Some(nummer))
}

/// Bankgironumret, sju eller åtta siffror (krav V10).
pub fn parse_bankgiro(input: &str) -> Result<String, GiroError> {
    parse_giro(input, 7)
}

/// Bankgironumret med bindestreck före de fyra sista siffrorna: `991-2346`.
pub fn format_bankgiro(nummer: &str) -> String {
    let (first, last) = nummer.split_at(nummer.len().saturating_sub(4));
    format!("{first}-{last}")
}

/// Plusgironumret, två till åtta siffror (krav V11).
pub fn parse_plusgiro(input: &str) -> Result<String, GiroError> {
    parse_giro(input, 2)
}

/// Plusgironumret med siffrorna före kontrollsiffran i par från höger: `28 65 43-4`.
pub fn format_plusgiro(nummer: &str) -> String {
    let (first, check) = nummer.split_at(nummer.len().saturating_sub(1));
    let mut text = String::new();
    for (index, digit) in first.chars().enumerate() {
        if index > 0 && (first.len() - index).is_multiple_of(2) {
            text.push(' ');
        }
        text.push(digit);
    }
    format!("{text}-{check}")
}

/// Clearingnumret, fyra siffror eller fem när det börjar på 8 (krav V12).
pub fn parse_clearingnummer(input: &str) -> Result<String, LengthError> {
    let digits = parse_digits(input).ok_or(LengthError)?;
    match digits.len() {
        4 => Ok(digits),
        5 if digits.starts_with('8') => Ok(digits),
        _ => Err(LengthError),
    }
}

/// Bankkontonumret, 2–10 siffror. Kontrollsiffran skiljer sig mellan bankerna och prövas inte
/// (krav V12).
pub fn parse_bankkontonummer(input: &str) -> Result<String, LengthError> {
    parse_digits(input)
        .filter(|digits| (2..=10).contains(&digits.len()))
        .ok_or(LengthError)
}

/// Bankkontot som det visas: `6789 1234567`.
pub fn format_bankkonto(clearingnummer: &str, nummer: &str) -> String {
    format!("{clearingnummer} {nummer}")
}

/// IBAN med versaler utan blanksteg (krav V13).
pub fn parse_iban(input: &str) -> Result<String, IbanError> {
    let iban = compact(input);
    let bytes = iban.as_bytes();
    if !(5..=34).contains(&bytes.len())
        || !is_alphanumeric(&iban)
        || !bytes[..2].iter().all(u8::is_ascii_uppercase)
        || !bytes[2..4].iter().all(u8::is_ascii_digit)
    {
        return Err(IbanError::Format);
    }
    if iban.starts_with(SVERIGE) && iban.len() != 24 {
        return Err(IbanError::Svenskt);
    }
    // Landskoden och kontrollsiffrorna flyttas sist, och A–Z räknas som 10–35.
    let remainder = bytes[4..]
        .iter()
        .chain(&bytes[..4])
        .fold(0, |remainder, byte| match byte {
            b'0'..=b'9' => (remainder * 10 + u32::from(byte - b'0')) % 97,
            _ => (remainder * 100 + u32::from(byte - b'A') + 10) % 97,
        });
    if remainder != 1 {
        return Err(IbanError::CheckDigit);
    }
    Ok(iban)
}

/// IBAN i grupper om fyra: `DE89 3704 0044 0532 0130 00`.
pub fn format_iban(iban: &str) -> String {
    let mut text = String::new();
    for (index, c) in iban.chars().enumerate() {
        if index > 0 && index.is_multiple_of(4) {
            text.push(' ');
        }
        text.push(c);
    }
    text
}

/// BIC med versaler utan blanksteg, 8 eller 11 bokstäver och siffror (krav V13).
pub fn parse_bic(input: &str) -> Result<String, LengthError> {
    let bic = compact(input);
    if matches!(bic.len(), 8 | 11) && is_alphanumeric(&bic) {
        Ok(bic)
    } else {
        Err(LengthError)
    }
}

/// Ett giro med minst `min` och högst åtta siffror, med kontrollsiffran sist.
fn parse_giro(input: &str, min: usize) -> Result<String, GiroError> {
    let digits = parse_digits(input)
        .filter(|digits| (min..=8).contains(&digits.len()))
        .ok_or(GiroError::Length)?;
    if luhn(&digits) {
        Ok(digits)
    } else {
        Err(GiroError::CheckDigit)
    }
}

/// Siffrorna utan blanksteg och bindestreck, eller `None` om något annat tecken finns med.
fn parse_digits(input: &str) -> Option<String> {
    let digits = without_separators(input);
    is_digits(&digits).then_some(digits)
}

/// Tankstreck blir bindestreck. Fakturor och webbplatser skriver ofta nummer med tankstreck.
pub(super) fn bindestreck(c: char) -> char {
    match c {
        '–' | '—' => '-',
        _ => c,
    }
}

fn without_separators(input: &str) -> String {
    input
        .chars()
        .map(bindestreck)
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

/// Versaler utan blanksteg.
fn compact(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn is_digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_alphanumeric(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sverige: N1–N4 i spec 003, och dessutom personnummer och samordningsnummer (krav V6).
    #[test]
    fn organisationsnummer_in_sweden() {
        for (input, digits, visat, personnummer) in [
            ("556677-8899", "5566778899", "556677-8899", false),
            (" 556677 8899 ", "5566778899", "556677-8899", false),
            ("16 5566778899", "5566778899", "556677-8899", false),
            ("811218-9876", "8112189876", "811218-9876", true),
            ("19811218-9876", "8112189876", "811218-9876", true),
            ("20000101-2384", "0001012384", "000101-2384", true),
            // Ett samordningsnummer har dagen plus 60.
            ("701063-2391", "7010632391", "701063-2391", true),
            ("19701063-2391", "7010632391", "701063-2391", true),
        ] {
            assert_eq!(
                parse_organisationsnummer("SE", input),
                Ok(Some(digits.to_owned())),
                "{input:?}"
            );
            assert_eq!(format_organisationsnummer("SE", digits), visat);
            assert_eq!(is_personnummer(digits), personnummer, "{input:?}");
        }
        for (input, error) in [
            ("556677-8898", OrganisationsnummerError::CheckDigit),
            ("811218-9875", OrganisationsnummerError::CheckDigit),
            ("556677-889", OrganisationsnummerError::Length),
            ("556677-88990", OrganisationsnummerError::Length),
            ("17 5566778899", OrganisationsnummerError::Length),
            ("55667a-8899", OrganisationsnummerError::Length),
            ("５５６６７７８８９９", OrganisationsnummerError::Length),
        ] {
            assert_eq!(
                parse_organisationsnummer("SE", input),
                Err(error),
                "{input:?}"
            );
        }
        for input in ["", "  "] {
            assert_eq!(parse_organisationsnummer("SE", input), Ok(None));
            assert_eq!(parse_organisationsnummer("DE", input), Ok(None));
        }
    }

    /// Andra länder: 1–30 tecken utan styrtecken, och inget mer (krav V7).
    #[test]
    fn organisationsnummer_in_other_countries() {
        let long = "å".repeat(30);
        for input in ["1", "HRB 12345 B", "556677-8898", &long] {
            assert_eq!(
                parse_organisationsnummer("DE", input),
                Ok(Some(input.to_owned())),
                "{input:?}"
            );
            assert_eq!(format_organisationsnummer("DE", input), input);
        }
        assert_eq!(
            parse_organisationsnummer("DE", " HRB 1 "),
            Ok(Some("HRB 1".to_owned()))
        );
        assert_eq!(
            parse_organisationsnummer("DE", &"å".repeat(31)),
            Err(OrganisationsnummerError::TooLong)
        );
        for input in ["HRB\n1", "HRB\u{7}1", "HRB\u{2028}1"] {
            assert_eq!(
                parse_organisationsnummer("DE", input),
                Err(OrganisationsnummerError::Styrtecken),
                "{input:?}"
            );
        }
    }

    /// Momsregistreringsnumret (krav V9 och risk R3).
    #[test]
    fn momsregistreringsnummer() {
        use MomsregistreringsnummerError::{CheckDigit, Length, Prefix, Svenskt};

        for (land, input, saved) in [
            ("SE", "se 556677-8899 01", "SE556677889901"),
            ("SE", "SE556677889901", "SE556677889901"),
            ("SE", "SE.556677.8899.01", "SE556677889901"),
            // En enskild firma har personnumrets siffror.
            ("SE", "SE811218987601", "SE811218987601"),
            ("DE", "de 123.456.789", "DE123456789"),
            ("GR", "EL123456789", "EL123456789"),
            ("GB", "GB123456789", "GB123456789"),
            ("GB", "XI123456789", "XI123456789"),
            ("NL", "NL123456789B01", "NL123456789B01"),
            ("RO", "RO12", "RO12"),
            ("DE", "DE1234567890123", "DE1234567890123"),
        ] {
            assert_eq!(
                parse_momsregistreringsnummer(land, input),
                Ok(Some(saved.to_owned())),
                "{land} {input:?}"
            );
        }
        for (land, input, error) in [
            ("SE", "SE556677889801", CheckDigit),
            ("SE", "SE556677889902", Svenskt),
            ("SE", "SE5566778899", Svenskt),
            ("SE", "SE55667788990101", Svenskt),
            ("SE", "SE55667A889901", Svenskt),
            ("SE", "556677889901", Prefix),
            ("SE", "DE123456789", Prefix),
            ("GR", "GR123456789", Prefix),
            ("DE", "SE556677889901", Prefix),
            ("DE", "D", Prefix),
            ("DE", "DE1", Length),
            ("DE", "DE12345678901234", Length),
            ("DE", "DE123_456", Length),
            ("DE", "DEåäö", Length),
        ] {
            assert_eq!(
                parse_momsregistreringsnummer(land, input),
                Err(error),
                "{land} {input:?}"
            );
        }
        assert_eq!(parse_momsregistreringsnummer("SE", " "), Ok(None));
        assert_eq!(momsprefix("GR"), ["EL"]);
        assert_eq!(momsprefix("GB"), ["GB", "XI"]);
        assert_eq!(momsprefix("SE"), ["SE"]);
    }

    /// Bankgirots två exempel och Mayas gränser (krav V10).
    #[test]
    fn bankgiro() {
        for (input, digits, visat) in [
            ("991-2346", "9912346", "991-2346"),
            ("9912346", "9912346", "991-2346"),
            (" 991 23 46 ", "9912346", "991-2346"),
            ("5555-5551", "55555551", "5555-5551"),
        ] {
            assert_eq!(parse_bankgiro(input), Ok(digits.to_owned()), "{input:?}");
            assert_eq!(format_bankgiro(digits), visat);
        }
        for (input, error) in [
            ("991-2345", GiroError::CheckDigit),
            ("5555-5550", GiroError::CheckDigit),
            ("991234", GiroError::Length),
            ("123456789", GiroError::Length),
            ("991-234a", GiroError::Length),
            ("", GiroError::Length),
        ] {
            assert_eq!(parse_bankgiro(input), Err(error), "{input:?}");
        }
    }

    /// Två till åtta siffror med kontrollsiffra (krav V11 och risk R1).
    #[test]
    fn plusgiro() {
        for (input, digits, visat) in [
            ("28 65 43-4", "2865434", "28 65 43-4"),
            ("2865434", "2865434", "28 65 43-4"),
            ("1-8", "18", "1-8"),
            ("12345674", "12345674", "1 23 45 67-4"),
        ] {
            assert_eq!(parse_plusgiro(input), Ok(digits.to_owned()), "{input:?}");
            assert_eq!(format_plusgiro(digits), visat);
        }
        for (input, error) in [
            ("28 65 43-5", GiroError::CheckDigit),
            ("0", GiroError::Length),
            ("123456782", GiroError::Length),
            ("28 65 43-x", GiroError::Length),
        ] {
            assert_eq!(parse_plusgiro(input), Err(error), "{input:?}");
        }
    }

    /// Clearingnumret och bankkontonumret, utan kontrollsiffra (krav V12 och risk R2).
    #[test]
    fn bankkonto() {
        for (input, digits) in [
            ("6789", "6789"),
            ("8123", "8123"),
            ("81234", "81234"),
            ("8123-4", "81234"),
        ] {
            assert_eq!(
                parse_clearingnummer(input),
                Ok(digits.to_owned()),
                "{input:?}"
            );
        }
        for input in ["67891", "678", "812345", "67a9", ""] {
            assert_eq!(parse_clearingnummer(input), Err(LengthError), "{input:?}");
        }
        for (input, digits) in [
            ("12", "12"),
            ("123 456-7", "1234567"),
            ("1234567890", "1234567890"),
        ] {
            assert_eq!(
                parse_bankkontonummer(input),
                Ok(digits.to_owned()),
                "{input:?}"
            );
        }
        for input in ["1", "12345678901", "12a", ""] {
            assert_eq!(parse_bankkontonummer(input), Err(LengthError), "{input:?}");
        }
        assert_eq!(format_bankkonto("6789", "1234567"), "6789 1234567");
    }

    /// IBAN med mod 97 (krav V13 och risk R4).
    #[test]
    fn iban() {
        for (input, saved, visat) in [
            (
                "DE89 3704 0044 0532 0130 00",
                "DE89370400440532013000",
                "DE89 3704 0044 0532 0130 00",
            ),
            (
                "se45 5000 0000 0583 9825 7466",
                "SE4550000000058398257466",
                "SE45 5000 0000 0583 9825 7466",
            ),
            (
                "GB82WEST12345698765432",
                "GB82WEST12345698765432",
                "GB82 WEST 1234 5698 7654 32",
            ),
        ] {
            assert_eq!(parse_iban(input), Ok(saved.to_owned()), "{input:?}");
            assert_eq!(format_iban(saved), visat);
        }
        let longest = "DE89".to_owned() + &"0".repeat(30);
        assert_eq!(parse_iban(&longest), Err(IbanError::CheckDigit));
        for (input, error) in [
            ("DE89 3704 0044 0532 0130 01", IbanError::CheckDigit),
            ("SE45 5000 0000 0583 9825 746", IbanError::Svenskt),
            ("SE45 5000 0000 0583 9825 7466 1", IbanError::Svenskt),
            (&(longest + "0"), IbanError::Format),
            ("DE89", IbanError::Format),
            ("8989370400440532013000", IbanError::Format),
            ("DEX9370400440532013000", IbanError::Format),
            ("DE89-3704-0044", IbanError::Format),
            ("DE89å", IbanError::Format),
            ("", IbanError::Format),
        ] {
            assert_eq!(parse_iban(input), Err(error), "{input:?}");
        }
    }

    /// BIC har 8 eller 11 bokstäver och siffror (krav V13).
    #[test]
    fn bic() {
        for (input, saved) in [("DEUTDEFF", "DEUTDEFF"), ("deut de ff 500", "DEUTDEFF500")] {
            assert_eq!(parse_bic(input), Ok(saved.to_owned()), "{input:?}");
        }
        for input in ["DEUTDEFF5", "DEUTDEF", "DEUTDEFF5000", "DEUTDEF-", ""] {
            assert_eq!(parse_bic(input), Err(LengthError), "{input:?}");
        }
    }

    /// Ett tankstreck i ett inklistrat nummer läses som ett bindestreck (krav V6, V7 och V9–V12).
    #[test]
    fn tankstreck() {
        for streck in ['–', '—'] {
            let med = |text: &str| text.replace('-', &streck.to_string());
            assert_eq!(
                parse_organisationsnummer("SE", &med("556677-8899")),
                Ok(Some("5566778899".to_owned()))
            );
            assert_eq!(
                parse_organisationsnummer("DE", &med("HRB 1-2")),
                Ok(Some("HRB 1-2".to_owned()))
            );
            assert_eq!(
                parse_momsregistreringsnummer("SE", &med("SE556677-889901")),
                Ok(Some("SE556677889901".to_owned()))
            );
            assert_eq!(parse_bankgiro(&med("991-2346")), Ok("9912346".to_owned()));
            assert_eq!(parse_bankgiro(&med("991-2345")), Err(GiroError::CheckDigit));
            assert_eq!(
                parse_plusgiro(&med("28 65 43 - 4")),
                Ok("2865434".to_owned())
            );
            assert_eq!(parse_clearingnummer(&med("8123-4")), Ok("81234".to_owned()));
            assert_eq!(
                parse_bankkontonummer(&med("123 456-7")),
                Ok("1234567".to_owned())
            );
        }
    }
}
