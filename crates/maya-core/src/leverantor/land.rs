//! Länderna som en leverantör kan ha (krav V5).
//!
//! Koderna och de svenska namnen ligger i `lander.tsv`, en rad per land med koden och namnet
//! åtskilda med tabb, och byggs in i programmet. De kommer från Unicode CLDR 49.0.0
//! (`cldr-localenames-full`, språket sv), utom 14 koder som inte är länder. Licensen är
//! Unicode-3.0 och ligger i `lander-LICENSE.txt`.
//!
//! Filen är i svensk bokstavsordning, med é, ç och ã som e, c och a, och listan visas i filens
//! ordning.

use std::sync::LazyLock;

/// Ett land eller område.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Land {
    /// Två versaler, till exempel `SE`.
    pub kod: &'static str,
    pub namn: &'static str,
}

const FILE: &str = include_str!("lander.tsv");

/// Filen är en del av programmet och prövas i testerna, så ett fel i den är ett fel i programmet.
static LANDER: LazyLock<Vec<Land>> = LazyLock::new(|| {
    FILE.lines()
        .map(|line| {
            let (kod, namn) = line
                .split_once('\t')
                .unwrap_or_else(|| panic!("okänd rad i lander.tsv: {line:?}"));
            Land { kod, namn }
        })
        .collect()
});

/// Alla länder i svensk bokstavsordning.
pub fn lander() -> &'static [Land] {
    &LANDER
}

/// Landet med koden, eller `None` för en kod som inte finns i listan.
pub fn land(kod: &str) -> Option<&'static Land> {
    lander().iter().find(|land| land.kod == kod)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// 250 länder med unika koder och namn, utan de 14 koderna som inte är länder (krav V5 och
    /// Q2).
    #[test]
    fn has_250_lander() {
        assert_eq!(lander().len(), 250);
        let koder: HashSet<&str> = lander().iter().map(|land| land.kod).collect();
        assert_eq!(koder.len(), 250, "en kod står två gånger");
        let namn: HashSet<&str> = lander().iter().map(|land| land.namn).collect();
        assert_eq!(namn.len(), 250, "ett namn står två gånger");
        for land in lander() {
            assert!(
                land.kod.len() == 2 && land.kod.bytes().all(|byte| byte.is_ascii_uppercase()),
                "{land:?}"
            );
            assert_eq!(land.namn, land.namn.trim(), "{land:?}");
            assert!(!land.namn.is_empty(), "{land:?}");
        }
        for kod in [
            "AC", "CP", "CQ", "DG", "EA", "EU", "EZ", "IC", "QO", "TA", "UN", "XA", "XB", "ZZ",
        ] {
            assert_eq!(land(kod), None, "{kod}");
        }
        assert_eq!(land("SE").unwrap().namn, "Sverige");
        assert_eq!(land("GR").unwrap().namn, "Grekland");
        assert_eq!(land("se"), None);
        assert_eq!(land(""), None);
    }

    /// Listan har svensk bokstavsordning, med å, ä och ö sist och é, ç och ã som e, c och a.
    #[test]
    fn swedish_order() {
        let place = |namn: &str| {
            lander()
                .iter()
                .position(|land| land.namn == namn)
                .unwrap_or_else(|| panic!("{namn} finns inte"))
        };
        assert_eq!(
            lander()[247..]
                .iter()
                .map(|land| land.namn)
                .collect::<Vec<_>>(),
            ["Åland", "Österrike", "Östtimor"]
        );
        assert!(place("Moçambique") < place("Moldavien"));
        assert!(place("Réunion") < place("Rumänien"));
        assert!(place("Samoa") < place("São Tomé och Príncipe"));
        assert!(place("São Tomé och Príncipe") < place("Saudiarabien"));
    }
}
