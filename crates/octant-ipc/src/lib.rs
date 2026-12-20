//! How the app and the background service talk: one JSON message per line over
//! a Unix socket that only the same user can open.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use octant_core::profile::MouseId;
use octant_core::stats::Summary;
use octant_core::trainer::Click;
use octant_core::{Gains, Vec2};
use serde::{Deserialize, Serialize};

/// Longest accepted message.
pub const MAX_MESSAGE: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Snapshot,
    SetEnabled(bool),
    Toggle,
    SetFineTuning(bool),
    /// Go back from the fine-tuned gains to the calibrated ones.
    ResetFineTuning,
    SetDpi(u32),
    /// `None` picks the mouse that moves first.
    SetMouse(Option<MouseId>),
    Mice,
    Profiles,
    SelectProfile(String),
    CreateProfile(String),
    DeleteProfile(String),
    SetGains(Gains),
    SaveCalibration {
        gains: Gains,
        baseline: Box<Summary>,
    },
    TrainerBegin,
    TrainerUseProfile(bool),
    /// Cursor position and all clicks with an id above `after`.
    TrainerPoll {
        after: u64,
    },
    TrainerEnd,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Response {
    Done,
    Failed(String),
    Snapshot(Box<Snapshot>),
    Mice(Vec<MouseId>),
    Profiles(Vec<String>),
    Trainer { position: Vec2, clicks: Vec<Click> },
}

/// Everything the app shows, taken at one moment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub enabled: bool,
    /// The mouse in use, or nothing while waiting for one.
    pub mouse: Option<MouseId>,
    /// Why there is no mouse, if something went wrong.
    pub problem: Option<String>,
    pub dpi: u32,
    pub fine_tuning: bool,
    pub profile: String,
    pub calibrated: Gains,
    pub current: Gains,
    pub baseline: Option<Summary>,
    pub uptime_s: u64,
    pub clicks: u64,
    pub reports_per_s: u32,
    /// Delay that Octant adds to a report, in microseconds.
    pub delay_us: Delay,
    pub speed_mm_s: f64,
    /// Figures for the recent flicks of this session.
    pub live: Summary,
    /// Over- and undershoot of the latest flicks, oldest first.
    pub recent: Vec<f64>,
    /// Gain that would suit every direction at once; 1 means it fits.
    pub overall: f64,
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Delay {
    pub typical: u32,
    /// 99 of 100 reports are faster than this.
    pub p99: u32,
}

/// One finished session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Seconds since 1970.
    pub ended: u64,
    pub profile: String,
    pub minutes: u64,
    pub flicks: usize,
    pub clean: f64,
    pub miss: f64,
}

pub fn socket_path() -> Result<PathBuf> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    Ok(PathBuf::from(folder).join("octant.sock"))
}

pub struct Client {
    stream: BufReader<UnixStream>,
}

impl Client {
    pub fn connect() -> Result<Self> {
        let path = socket_path()?;
        let stream = UnixStream::connect(&path).context("Octant is not running")?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        Ok(Self {
            stream: BufReader::new(stream),
        })
    }

    /// Sends one request and waits for the answer.
    pub fn ask(&mut self, request: &Request) -> Result<Response> {
        send(self.stream.get_mut(), request)?;
        match receive(&mut self.stream)?.context("Octant closed the connection")? {
            Response::Failed(reason) => bail!(reason),
            response => Ok(response),
        }
    }
}

pub fn send(stream: &mut impl Write, message: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    Ok(())
}

/// Reads one message, or nothing once the other side has hung up.
pub fn receive<T: for<'a> Deserialize<'a>>(stream: &mut impl BufRead) -> Result<Option<T>> {
    let mut line = Vec::new();
    stream.take(MAX_MESSAGE).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&line)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_trip() {
        let mut wire = Vec::new();
        let request = Request::SetGains([1.0, 0.95, 1.05, 1.0, 1.0, 1.0, 1.0, 1.0]);
        send(&mut wire, &request).unwrap();
        send(&mut wire, &Request::Quit).unwrap();
        let mut stream = wire.as_slice();
        assert_eq!(receive::<Request>(&mut stream).unwrap(), Some(request));
        assert_eq!(
            receive::<Request>(&mut stream).unwrap(),
            Some(Request::Quit)
        );
        assert_eq!(receive::<Request>(&mut stream).unwrap(), None);
    }

    #[test]
    fn broken_messages_are_errors_not_crashes() {
        assert!(receive::<Request>(&mut "{\"Nope\":1}\n".as_bytes()).is_err());
        assert!(receive::<Request>(&mut "\n".as_bytes()).is_err());
    }
}
