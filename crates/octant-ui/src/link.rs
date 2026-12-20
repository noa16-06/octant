//! The connection to the background service.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use octant_ipc::{Client, Request, Response};

/// What the app needs from the service. Tests put a made-up one in its place.
pub trait Link {
    fn ask(&mut self, request: Request) -> Result<Response>;
    fn start(&mut self) -> Result<()>;
}

#[derive(Default)]
pub struct Socket {
    client: Option<Client>,
}

impl Link for Socket {
    fn ask(&mut self, request: Request) -> Result<Response> {
        let client = match &mut self.client {
            Some(client) => client,
            none => none.insert(Client::connect()?),
        };
        let answer = client.ask(&request);
        // A refused request leaves the connection usable, but a broken one has
        // to be opened again. Reconnecting is cheap, so do it in both cases.
        if answer.is_err() {
            self.client = None;
        }
        answer
    }

    fn start(&mut self) -> Result<()> {
        // The service outlives this window, so closing it does not end the
        // correction in a running game.
        Command::new(service())
            .arg("run")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
            .context("cannot start octantd")
    }
}

/// The service next to this program, or else the one in PATH.
fn service() -> PathBuf {
    std::env::current_exe()
        .ok()
        .map(|me| me.with_file_name("octantd"))
        .filter(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from("octantd"))
}
