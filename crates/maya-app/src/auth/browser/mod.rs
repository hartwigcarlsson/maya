//! Det som sidorna behöver av webbläsaren: `navigator.credentials`, adressen, fokus och
//! `sessionStorage`. På servern finns samma funktioner utan verkan, eftersom händelserna som
//! anropar dem bara körs i webbläsaren.

#[cfg(feature = "hydrate")]
mod web;
#[cfg(feature = "hydrate")]
pub use web::*;

#[cfg(not(feature = "hydrate"))]
mod server;
#[cfg(not(feature = "hydrate"))]
pub use server::*;

/// Nyckeln i `sessionStorage` för meddelandet på `/konto` efter en registrering.
pub const REGISTERED: &str = "maya-registrerad";
