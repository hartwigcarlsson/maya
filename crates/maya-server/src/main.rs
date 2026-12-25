//! Programmet `maya`: webbgränssnitt, MCP-server, health check och databas i en process.

#![recursion_limit = "256"]

mod assets;
mod bearer;
mod config;
mod gate;
mod http;
mod kontoplan_form;
mod leverantor_form;
mod mcp;
mod oauth;
mod organisation_form;
mod rakenskapsar_form;

use std::{
    io::{self, IsTerminal},
    net::SocketAddr,
    process::ExitCode,
    time::Duration,
};

use clap::Parser;
use config::{Command, Config, PublicUrlError};
use maya_core::{
    Database, OpenError, OrganisationFileError,
    auth::{Actor, Auth, AuthError, Clock, CodeTarget, IssuedCode, SetupError, Url, User},
    oauth::{OAuth, OAuthError},
};
use tokio::{
    net::TcpListener,
    signal::unix::{Signal, SignalKind, signal},
    time::{MissedTickBehavior, interval, timeout},
};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, level_filters::LevelFilter, warn};
use tracing_subscriber::{
    filter::Targets, layer::SubscriberExt as _, util::SubscriberInitExt as _,
};

/// Så länge får pågående anrop på sig när servern stängs.
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(10);
/// Så länge väntar servern på att databasen stängs. Bara ett avbrutet anrop kan hålla kvar den.
const CLOSE_LIMIT: Duration = Duration::from_secs(1);
/// Hur ofta utgångna sessioner raderas (krav I8).
const PURGE_INTERVAL: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, thiserror::Error)]
enum RunError {
    #[error(transparent)]
    Database(#[from] OpenError),
    #[error(transparent)]
    OrganisationFile(#[from] OrganisationFileError),
    #[error(transparent)]
    PublicUrl(#[from] PublicUrlError),
    #[error(transparent)]
    Setup(#[from] SetupError),
    #[error("inloggningen: {0}")]
    Auth(#[from] AuthError),
    #[error("OAuth: {0}")]
    OAuth(#[from] OAuthError),
    #[error("Det finns ingen användare med e-postadressen {0}.")]
    UnknownEmail(String),
    #[error(
        "porten är upptagen: {0} används av ett annat program. Stäng det eller välj en annan port med --listen"
    )]
    AddressInUse(SocketAddr),
    #[error("det går inte att lyssna på {address}: {source}")]
    Listen {
        address: SocketAddr,
        source: io::Error,
    },
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Bara i debug-bygget, som `MAYA_TODAY`.
    #[cfg(debug_assertions)]
    #[error("MAYA_TODAY ska vara ett datum som 2026-12-22, inte {0:?}")]
    Today(String),
}

#[tokio::main]
async fn main() -> ExitCode {
    let config = Config::parse();
    let level = LevelFilter::from(config.log_level);
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .with_max_level(level)
        .with_target(false)
        .finish()
        .with(
            // På nivån trace skriver rmcp hela anropen och svaren, alltså leverantörernas namn,
            // nummer och personnummer (krav H8 i spec 007).
            Targets::new()
                .with_default(level)
                .with_target("rmcp", level.min(LevelFilter::DEBUG)),
        )
        .init();

    let result = match &config.command {
        None => run(&config).await,
        Some(Command::RegistrationCode { email }) => {
            registration_code(&config, email.as_deref()).await
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // Skrivs alltid, oavsett loggnivå.
        Err(RunError::UnknownEmail(email)) => {
            eprintln!("{}", RunError::UnknownEmail(email));
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("maya avbröts: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Klockan som servern räknar med. I debug-bygget kan `MAYA_TODAY` flytta den till en annan
/// dag i svensk tid, så att testerna kan sätta dagens datum (beslutet om dagens datum i plan
/// 005). Release-bygget har inte koden.
fn clock() -> Result<Clock, RunError> {
    #[cfg(debug_assertions)]
    if let Some(value) = std::env::var_os("MAYA_TODAY") {
        let text = value.to_string_lossy().into_owned();
        let day = maya_core::rakenskapsar::period::parse_date(&text)
            .ok()
            .filter(|_| text.len() == 10)
            .ok_or(RunError::Today(text))?;
        tracing::warn!("dagens datum är {day} enligt MAYA_TODAY, bara för tester");
        return Ok(Clock::default().moved_to(day));
    }
    Ok(Clock::default())
}

async fn run(config: &Config) -> Result<(), RunError> {
    let mut stop = StopSignal::new()?;
    // En adress som inte går att använda stoppar starten innan något annat görs.
    let given_url = config
        .public_url
        .as_deref()
        .map(|url| config::public_url(Some(url), 0))
        .transpose()?;

    // Databasen och företagens filer först. Porten öppnas när det går att svara.
    let db = Database::open(&config.data_dir).await?;
    db.check_organisation_files().await?;
    let listener = TcpListener::bind(config.listen).await.map_err(|source| {
        if source.kind() == io::ErrorKind::AddrInUse {
            RunError::AddressInUse(config.listen)
        } else {
            RunError::Listen {
                address: config.listen,
                source,
            }
        }
    })?;
    let address = listener.local_addr()?;
    let public_url = match given_url {
        Some(url) => url,
        None => config::public_url(None, address.port())?,
    };
    let auth = Auth::new(db.clone(), &public_url, clock()?)?;
    let oauth = OAuth::new(auth.clone(), &public_url);
    purge(&oauth).await?;
    debug!("lyssnar på {address}");
    // Krav S22: MCP-adressen på samma rad, så att den står i loggen när servern svarar.
    info!(
        "maya {} nås på {public_url} med databasen {}, och MCP på {}",
        env!("CARGO_PKG_VERSION"),
        std::path::absolute(db.path())?.display(),
        oauth.resource()
    );
    if !auth.has_users().await? {
        let issued = auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await?;
        info!("ny engångskod för ett nytt konto");
        // Skrivs alltid, oavsett loggnivå (krav K4).
        eprintln!(
            "{}",
            code_text(
                "Maya har inget konto ännu. Skapa det första på",
                &public_url,
                &issued
            )
        );
        eprintln!("En ny kod får du med: maya registration-code");
    }

    let shutdown = CancellationToken::new();
    tokio::spawn(purge_every_hour(oauth.clone(), shutdown.clone()));
    let server = axum::serve(
        listener,
        http::router(db.clone(), oauth, &public_url, address, &shutdown),
    )
    .with_graceful_shutdown(shutdown.clone().cancelled_owned());
    let mut server = tokio::spawn(server.into_future());

    tokio::select! {
        result = &mut server => result.map_err(io::Error::other)??,
        () = stop.received() => {
            info!("stänger");
            shutdown.cancel();
            match timeout(SHUTDOWN_LIMIT, &mut server).await {
                Ok(result) => result.map_err(io::Error::other)??,
                Err(_) => warn!("avbröt anrop som inte blev klara inom {} sekunder", SHUTDOWN_LIMIT.as_secs()),
            }
        }
    }

    if timeout(CLOSE_LIMIT, db.close()).await.is_err() {
        warn!("databasen användes fortfarande när servern stängdes");
    }
    info!("stängd");
    Ok(())
}

/// `maya registration-code`: skriver en engångskod på stdout (krav K5).
async fn registration_code(config: &Config, email: Option<&str>) -> Result<(), RunError> {
    let public_url = config::public_url(config.public_url.as_deref(), config.listen.port())?;
    let db = Database::open(&config.data_dir).await?;
    let auth = Auth::new(db.clone(), &public_url, clock()?)?;
    let user = match email {
        None => None,
        Some(email) => Some(
            auth.user_by_email(email)
                .await?
                .ok_or_else(|| RunError::UnknownEmail(email.to_owned()))?,
        ),
    };
    let target = user
        .as_ref()
        .map_or(CodeTarget::NewAccount, |user| CodeTarget::User(user.id));
    let issued = auth
        .create_registration_code(target, Actor::Operator)
        .await?;
    db.close().await;

    let heading = match &user {
        None => {
            info!("ny engångskod för ett nytt konto");
            "Engångskod för ett nytt konto. Skapa det på".to_owned()
        }
        Some(User {
            id, name, email, ..
        }) => {
            info!(user_id = id.0, "ny engångskod för en ny passkey");
            format!("Engångskod för en ny passkey till {name} ({email}). Lägg till den på")
        }
    };
    println!("{}", code_text(&heading, &public_url, &issued));
    Ok(())
}

/// Texten i krav K4 och K5. Koden står efter #, som aldrig skickas till servern.
fn code_text(heading: &str, public_url: &Url, issued: &IssuedCode) -> String {
    let code = &issued.code;
    let link = public_url
        .join(&format!("skapa-konto#{code}"))
        .expect("sökvägen är giltig");
    format!(
        "{heading}\n  {link}\nEngångskoden {code} gäller till {}.",
        maya_app::time::to_minute(issued.expires_at)
    )
}

/// Rensningen i T6, samma vid start och varje timme.
async fn purge(oauth: &OAuth) -> Result<(), OAuthError> {
    let purged = oauth.purge().await?;
    if purged.sessions > 0 {
        info!("raderade {} utgångna sessioner", purged.sessions);
    }
    if purged.tokens > 0 {
        info!("raderade {} utgångna eller upphörda tokens", purged.tokens);
    }
    if purged.expired_grants > 0 {
        info!(
            "{} godkännanden för AI-klienter upphörde utan giltig refresh token",
            purged.expired_grants
        );
    }
    Ok(())
}

/// Rensar en gång i timmen tills servern stängs.
async fn purge_every_hour(oauth: OAuth, shutdown: CancellationToken) {
    let mut ticks = interval(PURGE_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // Den första tickningen kommer direkt, och rensningen vid start är redan gjord.
    ticks.tick().await;
    loop {
        tokio::select! {
            _ = ticks.tick() => {
                if let Err(purge_error) = purge(&oauth).await {
                    error!("rensningen gick inte att göra: {purge_error}");
                }
            }
            () = shutdown.cancelled() => return,
        }
    }
}

/// Ctrl+C eller SIGTERM. Lyssnar från det att den skapas, alltså redan under starten.
struct StopSignal {
    interrupt: Signal,
    terminate: Signal,
}

impl StopSignal {
    fn new() -> io::Result<Self> {
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    async fn received(&mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => {}
            _ = self.terminate.recv() => {}
        }
    }
}
