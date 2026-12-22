//! PKCE med S256 (RFC 7636 avsnitt 4.6 och krav O13).

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

/// Den enda metoden som godtas (krav O7).
pub const METHOD: &str = "S256";

/// Om `BASE64URL(SHA256(verifier))` är lika med `challenge`.
pub fn verify(verifier: &str, challenge: &str) -> bool {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) == challenge
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s256_of_the_verifier() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r7wW1gFWFOEjXk";
        let challenge = "bwWFMyPfdG9qreDhH2lmftFx_dFeLDalzcT1gb_j68g";
        assert!(verify(verifier, challenge));
        assert!(!verify("fel", challenge));
        // plain: verifier som challenge godtas inte.
        assert!(!verify(verifier, verifier));
    }
}
