//! Flaggor, miljövariabler och standardvärden.

use std::{net::SocketAddr, path::PathBuf};

use clap::{Parser, Subcommand, ValueEnum};
use maya_core::auth::Url;
use tracing::level_filters::LevelFilter;
use url::Host;

/// Maya – ekonomi och bokföring för svenska företag och organisationer
#[derive(Debug, Parser)]
#[command(name = "maya", version)]
pub struct Config {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Adress och port som servern lyssnar på
    #[arg(
        long,
        env = "MAYA_LISTEN",
        default_value = "127.0.0.1:3000",
        global = true
    )]
    pub listen: SocketAddr,

    /// Katalog där databasen ligger
    #[arg(long, env = "MAYA_DATA_DIR", default_value = "./data", global = true)]
    pub data_dir: PathBuf,

    /// Adressen som användarna öppnar Maya på, till exempel https://maya.example.se.
    /// Standard är http://localhost med porten från --listen
    ///
    /// Passkeys är bundna till adressens värdnamn. Byts adressen slutar befintliga passkeys att
    /// fungera, och varje användare behöver då en ny med `maya registration-code --email <adress>`.
    #[arg(long, env = "MAYA_PUBLIC_URL", global = true)]
    pub public_url: Option<String>,

    /// Hur mycket som loggas
    #[arg(long, env = "MAYA_LOG_LEVEL", default_value = "info", global = true)]
    pub log_level: LogLevel,
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
pub enum Command {
    /// Skriver en engångskod för ett nytt konto, eller med --email en ny passkey till en
    /// användare. Fungerar medan servern körs
    RegistrationCode {
        /// E-postadressen till användaren som ska få en ny passkey
        #[arg(long)]
        email: Option<String>,
    },
}

/// Varför den offentliga adressen inte går att använda.
#[derive(Debug, thiserror::Error)]
pub enum PublicUrlError {
    #[error("--public-url {0} är ingen adress. Skriv den som https://maya.example.se")]
    Invalid(String),
    #[error(
        "--public-url {0} går inte att använda: passkeys kräver ett värdnamn med HTTPS, eller localhost"
    )]
    NoPasskeys(String),
    #[error(
        "--public-url {0} får inte ha någon sökväg eller query. Skriv bara adressen till servern"
    )]
    HasPath(String),
}

/// Den offentliga adressen: `given`, eller `http://localhost:<port>`. Webbläsare tillåter
/// passkeys bara för ett värdnamn med HTTPS eller för localhost (krav S8).
pub fn public_url(given: Option<&str>, port: u16) -> Result<Url, PublicUrlError> {
    let Some(given) = given else {
        return Ok(format!("http://localhost:{port}")
            .parse()
            .expect("adressen är giltig"));
    };
    let url: Url = given
        .parse()
        .map_err(|_| PublicUrlError::Invalid(given.to_owned()))?;
    let localhost = url.host() == Some(Host::Domain("localhost"));
    let allowed = match url.host() {
        Some(Host::Domain(_)) => url.scheme() == "https" || (url.scheme() == "http" && localhost),
        _ => false,
    };
    if !allowed {
        return Err(PublicUrlError::NoPasskeys(given.to_owned()));
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err(PublicUrlError::HasPath(given.to_owned()));
    }
    Ok(url)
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
        assert_eq!(config.public_url, None);
        assert!(config.command.is_none());
    }

    #[test]
    fn public_url_defaults_to_localhost_with_the_port() {
        let url = public_url(None, 41234).unwrap();

        assert_eq!(url.as_str(), "http://localhost:41234/");
        assert_eq!(url.host_str(), Some("localhost"));
    }

    #[test]
    fn public_url_is_checked() {
        for accepted in [
            "https://maya.example.se",
            "https://maya.example.se:8443/",
            "http://localhost:3000",
        ] {
            assert!(public_url(Some(accepted), 3000).is_ok(), "{accepted}");
        }
        assert_eq!(
            public_url(Some("https://maya.example.se"), 3000)
                .unwrap()
                .host_str(),
            Some("maya.example.se")
        );
        for rejected in [
            "http://192.168.1.10:3000",
            "https://10.0.0.1",
            "https://[::1]",
            "http://maya.example.se",
            "ftp://maya.example.se",
        ] {
            let error = public_url(Some(rejected), 3000).unwrap_err();
            assert!(
                matches!(error, PublicUrlError::NoPasskeys(_)),
                "{rejected}: {error}"
            );
            assert!(
                error
                    .to_string()
                    .contains("passkeys kräver ett värdnamn med HTTPS, eller localhost"),
                "{error}"
            );
        }
        for rejected in [
            "maya.example.se",
            "https://maya.example.se/maya",
            "https://maya.example.se/?a=1",
        ] {
            assert!(public_url(Some(rejected), 3000).is_err(), "{rejected}");
        }
    }

    #[test]
    fn registration_code_takes_the_server_flags() {
        let config = Config::try_parse_from([
            "maya",
            "registration-code",
            "--email",
            "anna@example.se",
            "--data-dir",
            "/tmp/maya",
            "--public-url",
            "https://maya.example.se",
        ])
        .unwrap();

        assert_eq!(
            config.command,
            Some(Command::RegistrationCode {
                email: Some("anna@example.se".into())
            })
        );
        assert_eq!(config.data_dir, PathBuf::from("/tmp/maya"));
        assert_eq!(
            config.public_url.as_deref(),
            Some("https://maya.example.se")
        );
    }
}
