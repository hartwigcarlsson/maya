//! Startpunkten i webbläsaren.

#![recursion_limit = "256"]

/// Tar över den sida som servern har renderat.
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn hydrate() {
    console_error_panic_hook::set_once();
    leptos::mount::hydrate_body(maya_app::App);
    // Webbläsartesterna väntar på det här attributet.
    maya_app::auth::browser::mark_hydrated();
}
