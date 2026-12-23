//! Ett konto: nummer, namn och kontogrupp (krav J1–J4), och sökningen i kontoplanen (krav S33).

/// En kontogrupp i företagets kontoplan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kontogrupp {
    pub nummer: u8,
    pub namn: String,
}

/// Ett konto i företagets kontoplan (krav J1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Konto {
    pub nummer: u16,
    pub namn: String,
    pub aktiv: bool,
    pub kontogrupp: u8,
    /// Kontot kom med när kontoplanen skapades. Annars är det ett eget konto.
    pub fran_urvalet: bool,
    /// Namnet i BAS 2026, för ett konto från urvalet vars namn har ändrats (krav W74 och W76).
    /// Läses ur händelsen "konto från urvalet".
    pub bas_namn: Option<String>,
}

impl Konto {
    /// Kontoklassen, den första siffran (krav J2).
    pub fn klass(&self) -> u8 {
        klass(self.nummer)
    }
}

/// Det längsta namn som ett konto får ha (krav J3).
pub const NAMN_MAX: usize = 200;

/// Varför ett kontonummer inte går att använda (krav J2, J4 och W75).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NummerError {
    Missing,
    /// Inte fyra siffror mellan 1000 och 8999.
    Format,
    /// Numret finns redan, med kontots namn.
    Exists {
        namn: String,
    },
    /// Numret finns redan på ett inaktivt konto, med kontots namn.
    ExistsInactive {
        namn: String,
    },
}

/// Varför ett kontonamn inte går att använda (krav J3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamnError {
    Missing,
    /// Över 200 tecken.
    TooLong,
    /// Radbrytningar eller andra styrtecken.
    Styrtecken,
}

/// Kontonumret, fyra siffror 1000–8999 (krav J2).
pub fn parse_nummer(input: &str) -> Result<u16, NummerError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(NummerError::Missing);
    }
    if input.len() != 4 || !input.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(NummerError::Format);
    }
    match input.parse() {
        Ok(nummer @ 1000..=8999) => Ok(nummer),
        _ => Err(NummerError::Format),
    }
}

/// Namnet utan blanksteg runt om, med 1–200 tecken och utan styrtecken (krav J3).
pub fn parse_namn(input: &str) -> Result<String, NamnError> {
    let namn = input.trim();
    if namn.is_empty() {
        return Err(NamnError::Missing);
    }
    if namn.chars().count() > NAMN_MAX {
        return Err(NamnError::TooLong);
    }
    // Styrtecknen är U+0000–U+001F och U+007F–U+009F, som CHECK i filen, och radskiljarna.
    if namn
        .chars()
        .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
    {
        return Err(NamnError::Styrtecken);
    }
    Ok(namn.to_owned())
}

/// Kontoklassen för ett nummer, den första siffran (krav J2).
pub fn klass(nummer: u16) -> u8 {
    u8::try_from(nummer / 1000).unwrap_or(u8::MAX)
}

/// Kontogruppen med det högsta numret som inte är större än kontonumrets två första siffror
/// (krav J4). `kontogrupper` är sorterade på nummer.
pub fn kontogrupp_for(kontogrupper: &[Kontogrupp], nummer: u16) -> Option<&Kontogrupp> {
    let prefix = nummer / 100;
    kontogrupper
        .iter()
        .rev()
        .find(|grupp| u16::from(grupp.nummer) <= prefix)
}

/// Om kontot matchar sökordet, som redan är utan blanksteg runt om och i gemener: numret från
/// början eller en del av namnet. `to_lowercase` gäller också å, ä och ö, som SQLite inte gör
/// om i `lower()` och `LIKE`.
pub(crate) fn matches(sok: &str, konto: &Konto) -> bool {
    sok.is_empty()
        || konto.nummer.to_string().starts_with(sok)
        || konto.namn.to_lowercase().contains(sok)
}

/// En flik i kontoplanen (krav S33 och W73).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Klass {
    #[default]
    Alla,
    /// En kontoklass, 1–8.
    En(u8),
    /// Kontoklass 5 och 6, "Övriga externa kostnader".
    FemSex,
}

impl Klass {
    /// Värdet i queryn: 1–8 eller `5-6`. Andra värden räknas som Alla.
    pub fn parse(input: &str) -> Self {
        match input {
            "5-6" => Self::FemSex,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" => {
                Self::En(input.parse().expect("en siffra"))
            }
            _ => Self::Alla,
        }
    }

    /// Om kontoklassen hör till fliken.
    pub fn contains(self, klass: u8) -> bool {
        match self {
            Self::Alla => true,
            Self::En(en) => en == klass,
            Self::FemSex => klass == 5 || klass == 6,
        }
    }
}

/// Vad kontoplanen visar (krav S33 och M19).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub klass: Klass,
    /// Nummer från början eller del av namnet, utan hänsyn till skiftläge. Tomt visar alla.
    pub sok: String,
    /// Visa också inaktiva konton.
    pub inaktiva: bool,
}
