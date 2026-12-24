//! Mayas kontoplan för aktiebolag (krav U2, U11, U14 och U16).
//!
//! Urvalet ligger i `aktiebolag.tsv` och byggs in i programmet med `include_str!`. Maya hämtar
//! inget utifrån.
//! Filen har en rad med rubrikerna och sedan en rad per kontogrupp, `kontogrupp`, nummer och
//! namn, och en rad per konto, `konto`, nummer, namn och kontogrupp, åtskilda med tabb.
//! Numren och namnen är ordagrant BAS 2026 v 1.1, med blanksteg och radbrytningar i följd som ett
//! blanksteg, och gruppernas namn med stor första bokstav och resten gemener, utom egennamnet
//! Sverige (U6).
//!
//! Ändras filen får urvalet ett nytt versionsnummer, en ny källa och ett nytt kontrollvärde, och
//! bara kontoplaner som skapas därefter påverkas (U16). Testet nedan låser version 1.

use std::sync::LazyLock;

/// En kontogrupp i BAS 2026.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kontogrupp {
    pub nummer: u8,
    pub namn: &'static str,
}

/// Ett konto i urvalet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Konto {
    pub nummer: u16,
    pub namn: &'static str,
    pub kontogrupp: u8,
}

/// Urvalet: alla kontogrupper i BAS 2026 och kontona i U14, sorterade på nummer.
#[derive(Debug)]
pub struct Urval {
    pub kontogrupper: Vec<Kontogrupp>,
    pub konton: Vec<Konto>,
}

/// Urvalets version, som kontoplanen sparar (U11).
pub const VERSION: i64 = 1;
/// Källan som kontoplanen sparar (U11).
pub const KALLA: &str = "Mayas kontoplan för aktiebolag, version 1, BAS 2026 v 1.1";
/// SHA-256 av `aktiebolag.tsv` i version 1 (Q2).
pub const SHA256: &str = "3abc1cd25f10e59d28d8f237f52a089ed13482a63b6cd46eb6bd8b94b3f61199";

const FILE: &str = include_str!("aktiebolag.tsv");
const HEADER: &str = "typ\tnummer\tnamn\tkontogrupp";

static URVAL: LazyLock<Urval> = LazyLock::new(|| parse(FILE));

/// Urvalet, läst ur filen som är inbyggd i programmet.
pub fn urval() -> &'static Urval {
    &URVAL
}

/// Läser filen. Den är en del av programmet och prövas i testerna, så ett fel är ett fel i
/// programmet.
fn parse(file: &'static str) -> Urval {
    let mut lines = file.lines();
    assert_eq!(
        lines.next(),
        Some(HEADER),
        "aktiebolag.tsv saknar rubrikerna"
    );
    let mut urval = Urval {
        kontogrupper: Vec::new(),
        konton: Vec::new(),
    };
    for line in lines {
        let fields: Vec<&'static str> = line.split('\t').collect();
        match fields.as_slice() {
            ["kontogrupp", nummer, namn] => urval.kontogrupper.push(Kontogrupp {
                nummer: nummer.parse().unwrap_or_else(|_| panic!("{line:?}")),
                namn,
            }),
            ["konto", nummer, namn, kontogrupp] => urval.konton.push(Konto {
                nummer: nummer.parse().unwrap_or_else(|_| panic!("{line:?}")),
                namn,
                kontogrupp: kontogrupp.parse().unwrap_or_else(|_| panic!("{line:?}")),
            }),
            _ => panic!("okänd rad i aktiebolag.tsv: {line:?}"),
        }
    }
    urval
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sha2::{Digest, Sha256};

    use super::*;

    const BAS_GROUPS: usize = 70;
    const KONTON: usize = 130;

    #[test]
    fn has_130_konton_and_70_kontogrupper() {
        let urval = urval();
        assert_eq!(urval.konton.len(), KONTON);
        assert_eq!(urval.kontogrupper.len(), BAS_GROUPS);
        let konton: HashSet<u16> = urval.konton.iter().map(|konto| konto.nummer).collect();
        assert_eq!(konton.len(), KONTON, "ett nummer står två gånger");
        let grupper: HashSet<u8> = urval.kontogrupper.iter().map(|g| g.nummer).collect();
        assert_eq!(grupper.len(), BAS_GROUPS, "en grupp står två gånger");
        assert!(urval.konton.is_sorted_by_key(|konto| konto.nummer));
        assert!(urval.kontogrupper.is_sorted_by_key(|grupp| grupp.nummer));
        for konto in &urval.konton {
            assert!((1000..=8999).contains(&konto.nummer), "{konto:?}");
        }
        for grupp in &urval.kontogrupper {
            assert!((10..=89).contains(&grupp.nummer), "{grupp:?}");
        }
    }

    /// Varje konto hör till gruppen med högst nummer som inte är större än kontots två första
    /// siffror (U6 och J4). Kontona hör till 44 grupper (U10).
    #[test]
    fn konton_belong_to_their_kontogrupp() {
        let urval = urval();
        let grupper: Vec<u8> = urval.kontogrupper.iter().map(|g| g.nummer).collect();
        for konto in &urval.konton {
            let first_two = u8::try_from(konto.nummer / 100).unwrap();
            let expected = grupper.iter().copied().filter(|g| *g <= first_two).max();
            assert_eq!(Some(konto.kontogrupp), expected, "{konto:?}");
        }
        for nummer in [3105, 3106, 3108, 3305, 3308] {
            let konto = urval.konton.iter().find(|k| k.nummer == nummer).unwrap();
            assert_eq!(konto.kontogrupp, 30, "{konto:?}");
        }
        let used: HashSet<u8> = urval.konton.iter().map(|k| k.kontogrupp).collect();
        assert_eq!(used.len(), 44);
    }

    /// Namnen följer J3, och gruppernas namn har stor första bokstav och resten gemener (U6).
    #[test]
    fn names_follow_the_rules() {
        let urval = urval();
        let names = urval
            .konton
            .iter()
            .map(|k| k.namn)
            .chain(urval.kontogrupper.iter().map(|g| g.namn));
        for name in names {
            assert_eq!(name, name.trim(), "{name:?}");
            assert!((1..=200).contains(&name.chars().count()), "{name:?}");
            assert!(!name.chars().any(char::is_control), "{name:?}");
            assert!(!name.contains("  "), "{name:?}");
        }
        for grupp in &urval.kontogrupper {
            let mut chars = grupp.namn.chars();
            let first = chars.next().unwrap();
            let rest: String = chars.collect();
            assert!(first.is_uppercase(), "{grupp:?}");
            // Egennamn behåller stor bokstav, beslutat 2026-12-23.
            let rest = rest.replace("Sverige", "sverige");
            assert_eq!(rest, rest.to_lowercase(), "{grupp:?}");
        }
        let grupp = |nummer| {
            urval
                .kontogrupper
                .iter()
                .find(|g| g.nummer == nummer)
                .unwrap()
        };
        assert_eq!(grupp(30).namn, "Huvudintäkter");
        assert_eq!(grupp(59).namn, "Reklam och pr");
        assert_eq!(grupp(42).namn, "Sålda handelsvaror vmb");
        assert_eq!(
            grupp(43).namn,
            "Inköp av råvaror och material i Sverige (råvaror och förnödenheter)"
        );
    }

    /// Eget kapital är bara kontona för aktiebolag (U15).
    #[test]
    fn eget_kapital_is_for_aktiebolag() {
        let konton: Vec<u16> = urval()
            .konton
            .iter()
            .map(|k| k.nummer)
            .filter(|n| (2000..2100).contains(n))
            .collect();
        assert_eq!(konton, [2081, 2091, 2093, 2098, 2099]);
    }

    /// Några konton ur U14, med namnen ordagrant.
    #[test]
    fn konton_from_u14() {
        let urval = urval();
        let konto = |nummer| *urval.konton.iter().find(|k| k.nummer == nummer).unwrap();
        assert_eq!(
            konto(1930),
            Konto {
                nummer: 1930,
                namn: "Företagskonto",
                kontogrupp: 19
            }
        );
        assert_eq!(
            konto(1630).namn,
            "Avräkning för skatter och avgifter (skattekonto)"
        );
        assert_eq!(konto(2081).namn, "Aktiekapital");
        assert_eq!(konto(8999).namn, "Årets resultat");
    }

    /// Källan i U11, och version 1 är låst till innehållet i `aktiebolag.tsv` (Q2, U16). Ändras
    /// filen ska urvalet få ett nytt versionsnummer, ett nytt kontrollvärde och en ny källa.
    #[test]
    fn version_1_is_locked() {
        assert_eq!(VERSION, 1);
        assert_eq!(
            KALLA,
            "Mayas kontoplan för aktiebolag, version 1, BAS 2026 v 1.1"
        );
        let digest = Sha256::digest(include_bytes!("aktiebolag.tsv"));
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, SHA256, "aktiebolag.tsv har ändrats");
    }
}
