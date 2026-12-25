//! Mayas kärna: databas, migrationer och logik. Känner inte till HTTP, Leptos eller MCP.

pub mod auth;
mod db;
pub mod forslag;
pub mod kontoplan;
pub mod leverantor;
mod luhn;
pub mod oauth;
pub mod organisation;
pub mod rakenskapsar;
mod status;

pub use db::{Database, OpenError, OrganisationFileError};
pub use status::{StatusError, SystemStatus, system_status};
