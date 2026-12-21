//! Mayas kärna: databas, migrationer och logik. Känner inte till HTTP, Leptos eller MCP.

pub mod auth;
mod db;
pub mod organisation;
mod status;

pub use db::{Database, OpenError};
pub use status::{StatusError, SystemStatus, system_status};
