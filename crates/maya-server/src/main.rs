//! Programmet `maya`: webbgränssnitt, MCP-server, health check och databas i en process.

#![recursion_limit = "256"]

mod assets;
mod config;
mod http;
mod mcp;

use std::{
    io::{self, IsTerminal},
    net::SocketAddr,
    process::ExitCode,
    time::Duration,
};

use clap::Parser;
use config::Config;
use maya_core::{Database, OpenError};
use tokio::{
    net::TcpListener,
    signal::unix::{Signal, SignalKind, signal},
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use tracing::{info, level_filters::LevelFilter, warn};

/// Så länge får pågående anrop på sig när servern stängs.
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(10);
/// Så länge väntar servern på att databasen stängs. Bara ett avbrutet anrop kan hålla kvar den.
const CLOSE_LIMIT: Duration = Duration::from_secs(1);

#[derive(Debug, thiserror::Error)]
enum RunError {
    #[error(transparent)]
    Database(#[from] OpenError),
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
}

#[tokio::main]
async fn main() -> ExitCode {
    let config = Config::parse();
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .with_max_level(LevelFilter::from(config.log_level))
        .with_target(false)
        .init();

    match run(config).await {
        Ok(()) => ExitCode::SUCCESS,
        // Skrivs alltid, oavsett loggnivå.
        Err(error) => {
            eprintln!("maya avbröts: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(config: Config) -> Result<(), RunError> {
    let mut stop = StopSignal::new()?;

    // Databasen först. Porten öppnas när det går att svara.
    let db = Database::open(&config.data_dir).await?;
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
    info!(
        "maya {} lyssnar på http://{address} med databasen {}",
        env!("CARGO_PKG_VERSION"),
        std::path::absolute(db.path())?.display()
    );

    let shutdown = CancellationToken::new();
    let server = axum::serve(listener, http::router(db.clone(), address, &shutdown))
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
