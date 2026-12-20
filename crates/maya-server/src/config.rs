//! Flaggor, miljövariabler och standardvärden.

use std::{net::SocketAddr, path::PathBuf};

use clap::{Parser, ValueEnum};
use tracing::level_filters::LevelFilter;

/// Maya – ekonomi och bokföring för svenska företag och organisationer
#[derive(Debug, Parser)]
#[command(name = "maya", version)]
pub struct Config {
    /// Adress och port som servern lyssnar på
    #[arg(long, env = "MAYA_LISTEN", default_value = "127.0.0.1:3000")]
    pub listen: SocketAddr,

    /// Katalog där databasen ligger
    #[arg(long, env = "MAYA_DATA_DIR", default_value = "./data")]
    pub data_dir: PathBuf,

    /// Hur mycket som loggas
    #[arg(long, env = "MAYA_LOG_LEVEL", default_value = "info")]
    pub log_level: LogLevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl From<LogLevel> for LevelFilter {
    fn from(level: LogLevel) -> Self {
        match level {
            LogLevel::Error => Self::ERROR,
            LogLevel::Warn => Self::WARN,
            LogLevel::Info => Self::INFO,
            LogLevel::Debug => Self::DEBUG,
            LogLevel::Trace => Self::TRACE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_has_defaults() {
        let config = Config::try_parse_from(["maya"]).unwrap();

        assert_eq!(config.listen.to_string(), "127.0.0.1:3000");
        assert_eq!(config.data_dir, PathBuf::from("./data"));
        assert_eq!(config.log_level, LogLevel::Info);
    }
}
