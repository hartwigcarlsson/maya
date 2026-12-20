//! Startar det riktiga programmet på en ledig port med en tillfällig datakatalog.

#![allow(dead_code, reason = "varje testfil använder sin del")]

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use sqlx::{Connection, SqliteConnection};
use tempfile::TempDir;

pub struct Server {
    child: Child,
    log: Arc<Mutex<Vec<String>>>,
    pub data_dir: TempDir,
    /// Adressen som servern skriver i loggen, till exempel `127.0.0.1:41234`.
    pub address: String,
}

impl Server {
    pub fn start() -> Self {
        let data_dir = tempfile::tempdir().unwrap();
        let mut child = maya(data_dir.path()).spawn().unwrap();
        let log = collect_log(&mut child);
        let mut server = Self {
            child,
            log,
            data_dir,
            address: String::new(),
        };
        let line = server.wait_for_log("lyssnar på http://");
        server.address = line
            .split("http://")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap()
            .to_owned();
        server
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    /// Väntar på en rad i loggen som innehåller `text`.
    pub fn wait_for_log(&mut self, text: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let log = self.log.lock().unwrap().clone();
            if let Some(line) = log.iter().find(|line| line.contains(text)) {
                return line.clone();
            }
            if Instant::now() > deadline || self.child.try_wait().unwrap().is_some() {
                panic!("\"{text}\" finns inte i loggen:\n{}", log.join("\n"));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn signal(&self, name: &str) {
        let status = Command::new("kill")
            .args(["-s", name, &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// Väntar tills programmet har avslutats och svarar med felkod och hur lång tid det tog.
    pub fn wait_for_exit(&mut self, limit: Duration) -> (ExitStatus, Duration) {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return (status, start.elapsed());
            }
            assert!(start.elapsed() < limit, "maya avslutades inte i tid");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Kör SQL i serverns databas från en egen connection.
    pub async fn sql(&self, statement: &'static str) {
        sql(self.data_dir.path(), statement).await;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Programmet med en ledig port och utan inställningar från omgivningen.
pub fn maya(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_maya"));
    command
        .env_remove("MAYA_LISTEN")
        .env_remove("MAYA_DATA_DIR")
        .env_remove("MAYA_LOG_LEVEL")
        .args(["--listen", "127.0.0.1:0", "--data-dir"])
        .arg(data_dir)
        .stderr(Stdio::piped());
    command
}

pub async fn sql(data_dir: &Path, statement: &'static str) {
    let url = format!("sqlite://{}", data_dir.join("maya.db").display());
    let mut conn = SqliteConnection::connect(&url).await.unwrap();
    sqlx::query(statement).execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
}

fn collect_log(child: &mut Child) -> Arc<Mutex<Vec<String>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let stderr = BufReader::new(child.stderr.take().unwrap());
    let sink = log.clone();
    thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            sink.lock().unwrap().push(line);
        }
    });
    log
}
