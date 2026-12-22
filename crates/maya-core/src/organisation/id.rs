//! Företagets id: ett NanoID med 21 tecken ur `A-Za-z0-9_-` (krav F1). Samma generator ger
//! client id för OAuth (krav C5).

use std::fmt;

#[cfg(test)]
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use rand::{TryRng, rngs::SysRng};

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";
const LENGTH: usize = 21;

/// Ett företags id. Samma i adressen, i registret, i filnamnet och i loggarna.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OrganisationId(String);

impl OrganisationId {
    /// Ett id som det står i en adress. `None` om det inte är ett NanoID (krav S17).
    pub fn parse(text: &str) -> Option<Self> {
        let valid = text.len() == LENGTH && text.bytes().all(|byte| ALPHABET.contains(&byte));
        valid.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for OrganisationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Var nya id kommer ifrån. Testerna kan bestämma dem i förväg.
#[derive(Clone, Debug, Default)]
pub(crate) enum Ids {
    #[default]
    Random,
    #[cfg(test)]
    Given(Arc<Mutex<VecDeque<String>>>),
}

impl Ids {
    /// Id:n i `ids` i tur och ordning, sedan slumpade.
    #[cfg(test)]
    pub(crate) fn given(ids: &[&str]) -> Self {
        Self::Given(Arc::new(Mutex::new(
            ids.iter().map(|id| (*id).to_owned()).collect(),
        )))
    }

    /// Nästa id som text, för andra id av samma slag, som client id.
    pub(crate) fn next_nanoid(&self) -> String {
        self.next().0
    }

    pub(crate) fn next(&self) -> OrganisationId {
        match self {
            Self::Random => random(),
            #[cfg(test)]
            Self::Given(ids) => ids
                .lock()
                .unwrap()
                .pop_front()
                .map_or_else(random, |id| OrganisationId::parse(&id).unwrap()),
        }
    }
}

/// Ett slumpat NanoID från operativsystemets slumpkälla.
fn random() -> OrganisationId {
    let mut bytes = [0u8; LENGTH];
    SysRng
        .try_fill_bytes(&mut bytes)
        .expect("operativsystemets slumpkälla svarar inte");
    // 256 är en jämn multipel av 64, så de sex lägsta bitarna ger varje tecken lika ofta.
    let id = bytes
        .iter()
        .map(|byte| char::from(ALPHABET[usize::from(byte & 63)]))
        .collect();
    OrganisationId(id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn random_ids_are_nanoids() {
        let ids: Vec<OrganisationId> = (0..1000).map(|_| random()).collect();
        for id in &ids {
            assert_eq!(id.as_str().len(), 21, "{id}");
            assert!(
                id.as_str().bytes().all(|byte| ALPHABET.contains(&byte)),
                "{id}"
            );
            assert_eq!(OrganisationId::parse(id.as_str()).as_ref(), Some(id));
        }
        let unique: HashSet<&OrganisationId> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len());
        let used: HashSet<u8> = ids.iter().flat_map(|id| id.as_str().bytes()).collect();
        assert_eq!(used.len(), 64);
    }

    #[test]
    fn parse_accepts_only_nanoids() {
        assert!(OrganisationId::parse("V1StGXR8_Z5jdHi6B-myT").is_some());
        for text in [
            "",
            "abc",
            "V1StGXR8_Z5jdHi6B-myTx",
            "V1StGXR8_Z5jdHi6B-my",
            "V1StGXR8_Z5jdHi6B-my.",
            "V1StGXR8_Z5jdHi6B-myå",
            "../../../../maya.db.x",
        ] {
            assert!(OrganisationId::parse(text).is_none(), "{text:?}");
        }
    }
}
