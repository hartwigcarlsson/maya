//! Företagsform och räkenskapsår i företagets fil (spec 005).

pub mod period;

#[cfg(test)]
mod tests;

pub use period::{DateError, EndError, Period, PeriodErrors, StartError};
