//! Inloggningen i webben.

#[cfg(feature = "hydrate")]
pub mod browser;

/// Sessionen som grinden släppte igenom anropet med. `None` på de öppna vägarna utan session.
#[cfg(feature = "ssr")]
pub fn current_session() -> Option<maya_core::auth::Session> {
    leptos::prelude::use_context::<http::request::Parts>()?
        .extensions
        .get::<maya_core::auth::Session>()
        .cloned()
}
