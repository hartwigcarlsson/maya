//! Reglerna för datum i ett räkenskapsår (krav Y1–Y6 och Y13, BFL 3 kap. 1 och 3 §§).
//!
//! Gränsen för arton månader räknas som i triggern i `0002_rakenskapsar.sql`: slutet ska vara
//! före den första dagen i månaden arton månader efter startmånaden. Eftersom ett år slutar den
//! sista dagen i en månad är det detsamma som "högst dagen före samma datum arton månader
//! efter starten" i Y4, och SQLite och jiff räknar likadant med den formen.

use std::fmt;

use jiff::{ToSpan, civil::Date};

/// Ett räkenskapsår: från och med `start` till och med `slut`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Period {
    pub start: Date,
    pub slut: Date,
}

impl fmt::Display for Period {
    /// Som `2026-01-01 – 2026-12-31`, med tankstreck (krav Y1).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} – {}", self.start, self.slut)
    }
}

/// Felet i Startdatum. Ett fel per fält, i ordningen i W61.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    Missing,
    Format,
    /// Före 2000-01-01 eller efter `latest`, dagen ett år efter i dag (krav Y5).
    OutOfRange {
        latest: Date,
    },
    NotFirstOfMonth,
}

/// Felet i Slutdatum. Fel om årets längd och om kalenderår står här (krav W61).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndError {
    Missing,
    Format,
    NotLastOfMonth,
    NotAfterStart,
    /// Längre än arton månader (BFL 3 kap. 3 §).
    TooLong,
    /// Ett normalt år ska ha tolv månader (BFL 3 kap. 1 §).
    NotTwelveMonths,
    /// Räkenskapsåret måste vara kalenderår (krav Y3).
    NotDecember,
}

/// Felen i ett räkenskapsår som användaren har skrivit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeriodErrors {
    pub start: Option<StartError>,
    pub slut: Option<EndError>,
}

/// Ett datum som det skrivs i formuläret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateError {
    Missing,
    Format,
}

/// Den tidigaste start som Maya godtar (krav Y5, risk R6).
pub const EARLIEST: Date = jiff::civil::date(2000, 1, 1);

/// Tolkar ett datum som `2026-01-01` eller `20260101`, med blanksteg runt om (krav W59). Andra
/// former, som `+002026-01-01`, och datum som inte finns, som `2026-02-31`, ger `Format`.
pub fn parse_date(input: &str) -> Result<Date, DateError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(DateError::Missing);
    }
    let digits: String = match text.as_bytes() {
        [y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2] => [*y1, *y2, *y3, *y4, *m1, *m2, *d1, *d2]
            .map(char::from)
            .iter()
            .collect(),
        bytes if bytes.len() == 8 => text.to_owned(),
        _ => return Err(DateError::Format),
    };
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(DateError::Format);
    }
    let number = |range: std::ops::Range<usize>| digits[range].parse::<i16>().expect("siffror");
    let (year, month, day) = (number(0..4), number(4..6), number(6..8));
    let (Ok(month), Ok(day)) = (i8::try_from(month), i8::try_from(day)) else {
        return Err(DateError::Format);
    };
    Date::new(year, month, day).map_err(|_| DateError::Format)
}

/// Den sista start som Maya godtar: ett år efter i dag (krav Y5).
pub fn latest_start(today: Date) -> Date {
    today.saturating_add(1.year())
}

/// Den sista dagen i den tolfte kalendermånaden från och med startens månad (krav Y2 och Y6).
fn twelve_months_from(start: Date) -> Date {
    start
        .first_of_month()
        .saturating_add(12.months())
        .yesterday()
        .expect("inom jiffs gränser")
}

/// Den första dag som slutet måste vara före: den första i månaden arton månader efter
/// startmånaden (krav Y4 och Y8).
pub fn eighteen_month_limit(start: Date) -> Date {
    start.first_of_month().saturating_add(18.months())
}

/// Kontrollerar det första räkenskapsåret i Maya med alla fält på en gång (krav Y2–Y5, W61).
/// `forsta` är kryssrutan för företagets första räkenskapsår, och `kalenderar` säger att året
/// måste sluta den 31 december.
pub fn first_year(
    start: &str,
    slut: &str,
    forsta: bool,
    kalenderar: bool,
    today: Date,
) -> Result<Period, PeriodErrors> {
    let mut errors = PeriodErrors::default();
    let latest = latest_start(today);
    let start = match parse_date(start) {
        Ok(date) if date < EARLIEST || date > latest => {
            errors.start = Some(StartError::OutOfRange { latest });
            Some(date)
        }
        Ok(date) if !forsta && date.day() != 1 => {
            errors.start = Some(StartError::NotFirstOfMonth);
            Some(date)
        }
        Ok(date) => Some(date),
        Err(DateError::Missing) => {
            errors.start = Some(StartError::Missing);
            None
        }
        Err(DateError::Format) => {
            errors.start = Some(StartError::Format);
            None
        }
    };
    let slut = match parse_date(slut) {
        Ok(date) => Some(date),
        Err(DateError::Missing) => {
            errors.slut = Some(EndError::Missing);
            None
        }
        Err(DateError::Format) => {
            errors.slut = Some(EndError::Format);
            None
        }
    };
    if let Some(slut) = slut {
        errors.slut = end_error(start, slut, errors.start.is_none(), forsta, kalenderar);
    }
    match (start, slut, errors == PeriodErrors::default()) {
        (Some(start), Some(slut), true) => Ok(Period { start, slut }),
        _ => Err(errors),
    }
}

/// Felet i ett slutdatum som går att tolka. Längden prövas bara när starten är godtagen, så att
/// en start mitt i en månad inte också ger ett fel om tolv månader.
fn end_error(
    start: Option<Date>,
    slut: Date,
    start_ok: bool,
    forsta: bool,
    kalenderar: bool,
) -> Option<EndError> {
    if slut != slut.last_of_month() {
        return Some(EndError::NotLastOfMonth);
    }
    let start = start?;
    if slut < start {
        return Some(EndError::NotAfterStart);
    }
    if !start_ok {
        return None;
    }
    if slut >= eighteen_month_limit(start) {
        return Some(if forsta {
            EndError::TooLong
        } else {
            EndError::NotTwelveMonths
        });
    }
    if !forsta && slut != twelve_months_from(start) {
        return Some(EndError::NotTwelveMonths);
    }
    if kalenderar && (slut.month(), slut.day()) != (12, 31) {
        return Some(EndError::NotDecember);
    }
    None
}

/// Året efter `senaste`: från dagen efter dess slut till den sista dagen i den tolfte
/// kalendermånaden (krav Y6). Gäller även efter ett förkortat eller förlängt första år.
pub fn next_year(senaste: Period) -> Period {
    let start = senaste.slut.tomorrow().expect("inom jiffs gränser");
    Period {
        start,
        slut: twelve_months_from(start),
    }
}

const MONTHS: [&str; 12] = [
    "januari",
    "februari",
    "mars",
    "april",
    "maj",
    "juni",
    "juli",
    "augusti",
    "september",
    "oktober",
    "november",
    "december",
];

/// Företagets räkenskapsår som det visas i företagsuppgifterna, av slutet på det senaste året
/// (krav Y13): "Kalenderår", "1 juli – 30 juni" eller "1 mars – sista februari".
pub fn describe(senaste: Period) -> String {
    let month = usize::try_from(senaste.slut.month()).expect("1–12");
    if month == 12 {
        return "Kalenderår".to_owned();
    }
    let first = MONTHS[month % 12];
    let last = if month == 2 {
        "sista februari".to_owned()
    } else {
        format!(
            "{} {}",
            senaste.slut.last_of_month().day(),
            MONTHS[month - 1]
        )
    };
    format!("1 {first} – {last}")
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    const TODAY: Date = date(2026, 12, 22);

    fn period(start: &str, slut: &str) -> Period {
        Period {
            start: start.parse().unwrap(),
            slut: slut.parse().unwrap(),
        }
    }

    fn normal(start: &str, slut: &str, kalenderar: bool) -> Result<Period, PeriodErrors> {
        first_year(start, slut, false, kalenderar, TODAY)
    }

    fn forsta(start: &str, slut: &str) -> Result<Period, PeriodErrors> {
        first_year(start, slut, true, false, TODAY)
    }

    fn end(error: EndError) -> Result<Period, PeriodErrors> {
        Err(PeriodErrors {
            start: None,
            slut: Some(error),
        })
    }

    fn start(error: StartError) -> Result<Period, PeriodErrors> {
        Err(PeriodErrors {
            start: Some(error),
            slut: None,
        })
    }

    /// Krav Y2 och Y3.
    #[test]
    fn normal_years() {
        assert_eq!(
            normal("2026-07-01", "2027-06-30", false),
            Ok(period("2026-07-01", "2027-06-30"))
        );
        assert_eq!(
            normal("2026-01-01", "2026-12-31", true),
            Ok(period("2026-01-01", "2026-12-31"))
        );
        assert_eq!(
            normal("2026-07-01", "2027-06-30", true),
            end(EndError::NotDecember)
        );
        assert_eq!(
            normal("2026-07-01", "2027-06-29", false),
            end(EndError::NotLastOfMonth)
        );
        assert_eq!(
            normal("2026-07-01", "2027-05-31", false),
            end(EndError::NotTwelveMonths)
        );
        assert_eq!(
            normal("2026-07-01", "2027-12-31", false),
            end(EndError::NotTwelveMonths)
        );
        // För kort och inte i december: felet om tolv månader kommer först (W61).
        assert_eq!(
            normal("2026-07-01", "2027-05-31", true),
            end(EndError::NotTwelveMonths)
        );
        assert_eq!(
            normal("2025-07-15", "2026-06-30", false),
            start(StartError::NotFirstOfMonth)
        );
        assert_eq!(
            normal("2026-07-01", "2026-06-30", false),
            end(EndError::NotAfterStart)
        );
        // Skottår.
        assert_eq!(
            normal("2027-03-01", "2028-02-29", false),
            Ok(period("2027-03-01", "2028-02-29"))
        );
        assert_eq!(
            normal("2027-03-01", "2028-02-28", false),
            end(EndError::NotLastOfMonth)
        );
    }

    /// Krav Y4 och risk R5.
    #[test]
    fn first_years() {
        assert_eq!(
            forsta("2026-03-31", "2026-03-31"),
            Ok(period("2026-03-31", "2026-03-31"))
        );
        assert_eq!(
            forsta("2025-07-15", "2026-12-31"),
            Ok(period("2025-07-15", "2026-12-31"))
        );
        assert_eq!(
            forsta("2025-07-01", "2026-12-31"),
            Ok(period("2025-07-01", "2026-12-31"))
        );
        assert_eq!(forsta("2025-07-15", "2027-01-31"), end(EndError::TooLong));
        assert_eq!(forsta("2025-07-01", "2027-01-31"), end(EndError::TooLong));
        assert_eq!(
            forsta("2025-08-31", "2027-01-31"),
            Ok(period("2025-08-31", "2027-01-31"))
        );
        assert_eq!(forsta("2025-08-31", "2027-02-28"), end(EndError::TooLong));
        assert_eq!(
            forsta("2025-07-15", "2026-06-29"),
            end(EndError::NotLastOfMonth)
        );
        assert_eq!(
            first_year("2025-07-15", "2026-06-30", true, true, TODAY),
            end(EndError::NotDecember)
        );
        assert_eq!(
            first_year("2025-07-15", "2026-12-31", true, true, TODAY),
            Ok(period("2025-07-15", "2026-12-31"))
        );
        assert_eq!(eighteen_month_limit(date(2025, 8, 31)), date(2027, 2, 1));
    }

    /// Krav Y5 och risk R6.
    #[test]
    fn bounds() {
        let latest = date(2027, 12, 22);
        assert_eq!(latest_start(TODAY), latest);
        assert_eq!(
            normal("1999-12-01", "2000-11-30", false),
            start(StartError::OutOfRange { latest })
        );
        assert_eq!(
            forsta("2027-12-23", "2027-12-31"),
            start(StartError::OutOfRange { latest })
        );
        assert_eq!(
            normal("2000-01-01", "2000-12-31", false),
            Ok(period("2000-01-01", "2000-12-31"))
        );
        assert_eq!(
            forsta("2027-12-22", "2027-12-31"),
            Ok(period("2027-12-22", "2027-12-31"))
        );
        assert_eq!(latest_start(date(2028, 2, 29)), date(2029, 2, 28));
    }

    /// Krav Y6 och Q2: nästa år efter ett förkortat och ett förlängt första år.
    #[test]
    fn next_years() {
        assert_eq!(
            next_year(period("2025-07-15", "2026-06-30")),
            period("2026-07-01", "2027-06-30")
        );
        assert_eq!(
            next_year(period("2025-03-01", "2026-08-31")),
            period("2026-09-01", "2027-08-31")
        );
        assert_eq!(
            next_year(period("2026-03-01", "2027-02-28")),
            period("2027-03-01", "2028-02-29")
        );
        assert_eq!(
            next_year(period("2027-03-01", "2028-02-29")),
            period("2028-03-01", "2029-02-28")
        );
        assert_eq!(
            next_year(period("2026-01-01", "2026-12-31")),
            period("2027-01-01", "2027-12-31")
        );
    }

    /// Krav W59 och D21.
    #[test]
    fn parse() {
        for text in ["2026-01-01", "20260101", " 2026-01-01 "] {
            assert_eq!(parse_date(text), Ok(date(2026, 1, 1)), "{text:?}");
        }
        for text in [
            "2026-02-31",
            "2026-1-01",
            "+002026-01-01",
            "2026-01-01T00:00",
            "2026/01/01",
            "2026-13-01",
            "20261301",
            "2026-00-10",
            "2026-01-+1",
            "２０２６-01-01",
        ] {
            assert_eq!(parse_date(text), Err(DateError::Format), "{text:?}");
        }
        assert_eq!(parse_date("  "), Err(DateError::Missing));
        assert_eq!(parse_date("0226-01-01"), Ok(date(226, 1, 1)));
        assert_eq!(
            normal("0226-01-01", "0226-12-31", false),
            start(StartError::OutOfRange {
                latest: date(2027, 12, 22)
            })
        );
        assert_eq!(
            normal("", "", false),
            Err(PeriodErrors {
                start: Some(StartError::Missing),
                slut: Some(EndError::Missing)
            })
        );
        assert_eq!(
            normal("2026/01/01", "2026-12-31", false),
            start(StartError::Format)
        );
    }

    /// Krav Y1 och Y13.
    #[test]
    fn text() {
        assert_eq!(
            period("2026-01-01", "2026-12-31").to_string(),
            "2026-01-01 – 2026-12-31"
        );
        for (slut, text) in [
            ("2026-12-31", "Kalenderår"),
            ("2027-06-30", "1 juli – 30 juni"),
            ("2027-02-28", "1 mars – sista februari"),
            ("2028-02-29", "1 mars – sista februari"),
            ("2027-04-30", "1 maj – 30 april"),
            ("2027-11-30", "1 december – 30 november"),
            ("2027-01-31", "1 februari – 31 januari"),
        ] {
            assert_eq!(describe(period("2026-07-01", slut)), text, "{slut}");
        }
    }
}
