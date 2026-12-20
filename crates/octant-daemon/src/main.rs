//! octantd: scales the mouse by direction while you play.

mod brain;
mod server;
mod shared;
mod store;

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use octant_core::engine::Engine;
use octant_input::{first_to_move, mice, now_us, Bridge, Mouse};
use octant_ipc::{Client, Request, Response};

use brain::{Brain, Event};
use server::lock;
use shared::Shared;
use store::Store;

#[derive(Parser)]
#[command(
    version,
    about = "Evens out your aim in every direction, with any mouse"
)]
struct Args {
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Run in this terminal (the default)
    Run,
    /// Switch scaling on
    On,
    /// Switch scaling off; the mouse keeps working as normal
    Off,
    /// Switch between on and off; bind this to a key
    Toggle,
    /// Start a game with Octant on, and switch it off afterwards
    Play {
        /// The game and its arguments, for Steam: octantd play -- %command%
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<std::ffi::OsString>,
    },
    /// Show what Octant is doing
    Status,
    /// List the mice Octant can use
    Mice,
    /// Stop Octant and hand the mouse back
    Stop,
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn interrupt(_: libc::c_int) {
    INTERRUPTED.store(true, Relaxed);
}

fn main() -> ExitCode {
    let result = match Args::parse().action.unwrap_or(Action::Run) {
        Action::Run => run(),
        Action::On => ask(Request::SetEnabled(true)),
        Action::Off => ask(Request::SetEnabled(false)),
        Action::Toggle => ask(Request::Toggle).and_then(|()| status()),
        Action::Stop => ask(Request::Quit),
        Action::Status => status(),
        Action::Mice => {
            for mouse in mice() {
                println!("{}  {}", mouse.path.display(), mouse.name);
            }
            Ok(())
        }
        Action::Play { command } => return play(&command),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("octantd: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn ask(request: Request) -> Result<()> {
    Client::connect()?.ask(&request).map(drop)
}

fn status() -> Result<()> {
    let Response::Snapshot(now) = Client::connect()?.ask(&Request::Snapshot)? else {
        anyhow::bail!("unexpected answer");
    };
    let mouse = match (&now.mouse, &now.problem) {
        (Some(mouse), _) => mouse.name.clone(),
        (None, Some(problem)) => problem.clone(),
        (None, None) => "waiting for a mouse".to_owned(),
    };
    println!("Octant is {}", if now.enabled { "on" } else { "off" });
    println!("Mouse    {mouse}");
    println!("Profile  {}", now.profile);
    println!(
        "Flicks   {} ({:.0}% clean)",
        now.live.flicks,
        now.live.clean * 100.0
    );
    println!(
        "Delay    {} µs (99%: {} µs)",
        now.delay_us.typical, now.delay_us.p99
    );
    Ok(())
}

/// Runs a game with Octant on. Trouble with Octant never stops the game.
fn play(command: &[std::ffi::OsString]) -> ExitCode {
    if let Err(error) = start_if_needed().and_then(|()| ask(Request::SetEnabled(true))) {
        eprintln!("octantd: playing without Octant: {error:#}");
    }
    let status = Command::new(&command[0]).args(&command[1..]).status();
    if let Err(error) = ask(Request::SetEnabled(false)) {
        eprintln!("octantd: {error:#}");
    }
    match status {
        Ok(status) => {
            let code = status
                .code()
                .or(status.signal().map(|s| 128 + s))
                .unwrap_or(1);
            ExitCode::from(u8::try_from(code).unwrap_or(1))
        }
        Err(error) => {
            eprintln!(
                "octantd: cannot start {}: {error}",
                command[0].to_string_lossy()
            );
            ExitCode::from(127)
        }
    }
}

fn start_if_needed() -> Result<()> {
    if Client::connect().is_ok() {
        return Ok(());
    }
    Command::new(std::env::current_exe()?)
        .arg("run")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("cannot start octantd")?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Client::connect().is_err() {
        anyhow::ensure!(Instant::now() < deadline, "octantd did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn run() -> Result<()> {
    let listener = server::bind()?;
    let shared = Arc::new(Shared::new());
    let brain = Arc::new(Mutex::new(Brain::new(Store::open()?, shared.clone())));

    let handler = interrupt as extern "C" fn(libc::c_int);
    // SAFETY: the handler only writes to an atomic.
    unsafe {
        libc::signal(libc::SIGINT, handler as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handler as libc::sighandler_t);
    }

    let (events, inbox) = mpsc::channel();
    let thinking = brain.clone();
    std::thread::spawn(move || {
        let mut last_tick = Instant::now();
        loop {
            match inbox.recv_timeout(Duration::from_millis(100)) {
                Ok(event) => lock(&thinking).handle(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if last_tick.elapsed() >= Duration::from_millis(100) {
                last_tick = Instant::now();
                lock(&thinking).tick();
            }
        }
    });
    let answering = brain.clone();
    std::thread::spawn(move || server::serve(listener, answering));

    if let Err(error) = go_realtime() {
        eprintln!("octantd: running at normal priority: {error:#}");
    }

    // The mouse loop stays on the main thread: if it ever fails, the whole
    // process ends and the kernel gives the real mouse back.
    while !stopping(&shared) {
        shared.reopen.store(false, Relaxed);
        let wanted = lock(&brain).settings.mouse.clone();
        let mouse = match &wanted {
            Some(id) => mice()
                .into_iter()
                .find(|m| (&m.name, m.vendor, m.product) == (&id.name, id.vendor, id.product)),
            None => first_to_move(Duration::from_millis(500)),
        };
        let Some(mouse) = mouse else {
            let reason = match wanted {
                _ if mice().is_empty() => {
                    "No mouse may be read yet. Run ./install.sh once, then plug the mouse in again"
                        .to_owned()
                }
                Some(id) => format!("{} is not connected", id.name),
                None => "Move your mouse so Octant can find it".to_owned(),
            };
            let _ = events.send(Event::Problem(reason));
            if !stopping(&shared) {
                std::thread::sleep(Duration::from_millis(200));
            }
            continue;
        };
        if let Err(error) = carry(&mouse, &shared, &events) {
            let _ = events.send(Event::Problem(format!("{error:#}")));
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    lock(&brain).finish_session();
    let _ = std::fs::remove_file(octant_ipc::socket_path()?);
    Ok(())
}

/// Asks the system's RealtimeKit to run this thread ahead of normal programs.
///
/// The kernel only buffers about 20 mouse reports. A game that keeps every
/// core busy could otherwise delay Octant long enough to lose movement. The
/// threads started earlier are not affected.
fn go_realtime() -> Result<()> {
    // RealtimeKit insists on a limit, so a runaway thread cannot lock the PC.
    let limit = libc::rlimit {
        rlim_cur: 100_000,
        rlim_max: 100_000,
    };
    // SAFETY: `limit` is a valid structure.
    if unsafe { libc::setrlimit(libc::RLIMIT_RTTIME, &limit) } != 0 {
        return Err(std::io::Error::last_os_error()).context("cannot set the time limit");
    }
    let id = std::process::id().to_string();
    let answer = Command::new("busctl")
        .args([
            "--system",
            "call",
            "org.freedesktop.RealtimeKit1",
            "/org/freedesktop/RealtimeKit1",
        ])
        .args([
            "org.freedesktop.RealtimeKit1",
            "MakeThreadRealtimeWithPID",
            "ttu",
            &id,
            &id,
            "5",
        ])
        .stdin(Stdio::null())
        .output()
        .context("cannot run busctl")?;
    anyhow::ensure!(
        answer.status.success(),
        "{}",
        String::from_utf8_lossy(&answer.stderr).trim()
    );
    Ok(())
}

fn stopping(shared: &Shared) -> bool {
    INTERRUPTED.load(Relaxed) || shared.stop.load(Relaxed)
}

/// Passes one mouse on until it is unplugged or no longer wanted.
fn carry(mouse: &Mouse, shared: &Shared, events: &Sender<Event>) -> Result<()> {
    let mut bridge = Bridge::open(mouse)?;
    let _ = events.send(Event::Connected(mouse.clone()));
    let mut engine = Engine::default();
    // Reports of one batch, sent on only after the game has them.
    let mut done: Vec<Event> = Vec::with_capacity(32);

    while !stopping(shared) && !shared.reopen.load(Relaxed) {
        if !bridge.wait(Duration::from_millis(200))? {
            continue;
        }
        bridge.pump(|frame| {
            let (dx, dy) = match shared.gains() {
                Some(gains) => engine.process(frame.dx, frame.dy, frame.t_us, &gains),
                None => {
                    engine.reset();
                    (frame.dx, frame.dy)
                }
            };
            done.push(Event::Report {
                t_us: frame.t_us,
                hand: [frame.dx, frame.dy],
                out: [dx, dy],
                delay_us: 0,
                buttons: std::array::from_fn(|i| frame.buttons.get(i).copied()),
            });
            (dx, dy)
        })?;
        let sent = now_us();
        for mut event in done.drain(..) {
            if let Event::Report { t_us, delay_us, .. } = &mut event {
                *delay_us = u32::try_from(sent.saturating_sub(*t_us)).unwrap_or(u32::MAX);
            }
            let _ = events.send(event);
        }
    }
    Ok(())
}
