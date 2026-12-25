//! Luhn-algoritmen, som Bankgirot kallar 10-modulen: kontrollsiffran i organisationsnummer (krav N1
//! i spec 003), bankgiro och plusgiro (krav V10 och V11 i spec 007).

/// Om kontrollsiffran, som är den sista, stämmer. `digits` är bara siffrorna 0–9.
pub(crate) fn luhn(digits: &str) -> bool {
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
