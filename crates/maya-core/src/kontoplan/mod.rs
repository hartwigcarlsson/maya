//! Företagets kontoplan: kontogrupperna, kontona och händelserna för dem (spec 006).
//!
//! Tabellerna ligger i företagets fil och skapas av `org_migrations/0003_kontoplan.sql`.
//! Kontoplanen börjar som en kopia av Mayas kontoplan för aktiebolag i [`urval`].

pub mod urval;

#[cfg(test)]
pub(crate) mod tests;
