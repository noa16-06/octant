//! Reads a real mouse and passes its events on through a virtual one.
//!
//! While the bridge is open the real mouse is grabbed, so the game only sees
//! the virtual one. The kernel drops the grab as soon as this process ends,
//! however it ends, and the real mouse works again.

use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{
    AttributeSet, BusType, Device, EventSummary, EventType, InputEvent, InputId, KeyCode,
    RelativeAxisCode, SynchronizationCode,
};

/// The virtual mouse says openly what it is. It does not copy the name of the
/// real mouse, because hiding from a game is not what Octant is for.
pub const VIRTUAL_NAME: &str = "Octant Virtual Mouse";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mouse {
    pub path: PathBuf,
    pub name: String,
    pub vendor: u16,
    pub product: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// One complete report from the mouse.
#[derive(Debug)]
pub struct Frame<'a> {
    pub dx: i32,
    pub dy: i32,
    /// Monotonic kernel time of the report.
    pub t_us: u64,
    /// Main buttons that changed, with `true` for pressed.
    pub buttons: &'a [(Button, bool)],
}

/// Monotonic clock in microseconds, the same one as [`Frame::t_us`].
pub fn now_us() -> u64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid place for the result.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    time.tv_sec as u64 * 1_000_000 + time.tv_nsec as u64 / 1000
}

fn is_mouse(device: &Device) -> bool {
    device.name() != Some(VIRTUAL_NAME)
        && device
            .supported_keys()
            .is_some_and(|k| k.contains(KeyCode::BTN_LEFT))
        && device.supported_relative_axes().is_some_and(|a| {
            a.contains(RelativeAxisCode::REL_X) && a.contains(RelativeAxisCode::REL_Y)
        })
}

fn describe(path: PathBuf, device: &Device) -> Mouse {
    Mouse {
        path,
        name: device.name().unwrap_or("Unnamed mouse").to_owned(),
        vendor: device.input_id().vendor(),
        product: device.input_id().product(),
    }
}

/// All mice this user may read.
pub fn mice() -> Vec<Mouse> {
    let mut found: Vec<Mouse> = evdev::enumerate()
        .filter(|(_, device)| is_mouse(device))
        .map(|(path, device)| describe(path, &device))
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// Waits until one of the mice moves. This is how Octant finds the right one,
/// since many keyboards also claim to be a mouse.
pub fn first_to_move(timeout: Duration) -> Option<Mouse> {
    let mut devices: Vec<(PathBuf, Device)> = evdev::enumerate()
        .filter(|(_, device)| is_mouse(device))
        .collect();
    if devices.is_empty() {
        std::thread::sleep(timeout);
        return None;
    }
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let fds: Vec<RawFd> = devices.iter().map(|(_, d)| d.as_raw_fd()).collect();
        for index in wait_readable(&fds, left).ok()? {
            let (path, device) = &mut devices[index];
            let Ok(events) = device.fetch_events() else {
                return None;
            };
            let moved = events
                .filter(|e| e.event_type() == EventType::RELATIVE)
                .any(|e| {
                    [RelativeAxisCode::REL_X.0, RelativeAxisCode::REL_Y.0].contains(&e.code())
                });
            if moved {
                return Some(describe(path.clone(), device));
            }
        }
    }
}

/// Returns the indexes of the readable descriptors, none after the timeout.
fn wait_readable(fds: &[RawFd], timeout: Duration) -> io::Result<Vec<usize>> {
    let mut polls: Vec<libc::pollfd> = fds
        .iter()
        .map(|&fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let millis = i32::try_from(timeout.as_millis())
        .unwrap_or(i32::MAX)
        .max(1);
    // SAFETY: `polls` is a valid array of the given length.
    let count = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, millis) };
    if count < 0 {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::Interrupted {
            Ok(Vec::new())
        } else {
            Err(error)
        };
    }
    Ok(polls
        .iter()
        .enumerate()
        .filter(|(_, p)| p.revents != 0)
        .map(|(i, _)| i)
        .collect())
}

pub struct Bridge {
    source: Device,
    output: VirtualDevice,
    pending: Vec<InputEvent>,
    buttons: Vec<(Button, bool)>,
    delta: [i32; 2],
}

impl Bridge {
    /// Takes over a mouse. Waits for held buttons to be released first, since
    /// the desktop would otherwise never see the release.
    pub fn open(mouse: &Mouse) -> Result<Self> {
        let mut source = Device::open(&mouse.path)
            .with_context(|| format!("cannot open {}", mouse.path.display()))?;
        if !is_mouse(&source) {
            bail!("{} is not a mouse", mouse.path.display());
        }
        use_monotonic_clock(&source)?;

        let mut keys = AttributeSet::<KeyCode>::new();
        for key in source.supported_keys().into_iter().flatten() {
            keys.insert(key);
        }
        let mut axes = AttributeSet::<RelativeAxisCode>::new();
        for axis in source.supported_relative_axes().into_iter().flatten() {
            axes.insert(axis);
        }
        let output = VirtualDevice::builder()
            .context("cannot open /dev/uinput; run ./install.sh once to get access")?
            .name(VIRTUAL_NAME)
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0, 0, 1))
            .with_keys(&keys)?
            .with_relative_axes(&axes)?
            .build()
            .context("cannot create the virtual mouse")?;
        // Give the desktop time to find the new mouse, or it misses the start.
        std::thread::sleep(Duration::from_millis(300));

        let deadline = Instant::now() + Duration::from_secs(10);
        while source.get_key_state()?.iter().next().is_some() {
            if Instant::now() > deadline {
                bail!("a button of {} is still held down", mouse.name);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        source.grab().with_context(|| {
            format!(
                "cannot take over {}; another tool may already use it",
                mouse.name
            )
        })?;

        Ok(Self {
            source,
            output,
            pending: Vec::with_capacity(16),
            buttons: Vec::with_capacity(4),
            delta: [0; 2],
        })
    }

    /// Waits for the mouse. Returns `false` if nothing came in time.
    pub fn wait(&self, timeout: Duration) -> Result<bool> {
        Ok(!wait_readable(&[self.source.as_raw_fd()], timeout)?.is_empty())
    }

    /// Passes on everything that has arrived. `transform` gets each report and
    /// returns the movement to send instead.
    pub fn pump(&mut self, mut transform: impl FnMut(&Frame) -> (i32, i32)) -> Result<()> {
        for event in self.source.fetch_events()? {
            match event.destructure() {
                EventSummary::RelativeAxis(_, RelativeAxisCode::REL_X, value) => {
                    self.delta[0] += value
                }
                EventSummary::RelativeAxis(_, RelativeAxisCode::REL_Y, value) => {
                    self.delta[1] += value
                }
                EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _) => {
                    let t_us = event
                        .timestamp()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_micros() as u64);
                    let frame = Frame {
                        dx: self.delta[0],
                        dy: self.delta[1],
                        t_us,
                        buttons: &self.buttons,
                    };
                    let (dx, dy) = transform(&frame);
                    self.delta = [0; 2];
                    self.buttons.clear();
                    for (axis, value) in
                        [(RelativeAxisCode::REL_X, dx), (RelativeAxisCode::REL_Y, dy)]
                    {
                        if value != 0 {
                            self.pending.push(InputEvent::new(
                                EventType::RELATIVE.0,
                                axis.0,
                                value,
                            ));
                        }
                    }
                    if !self.pending.is_empty() {
                        self.output.emit(&self.pending)?;
                        self.pending.clear();
                    }
                }
                EventSummary::Key(_, key, value) => {
                    let button = match key {
                        KeyCode::BTN_LEFT => Some(Button::Left),
                        KeyCode::BTN_RIGHT => Some(Button::Right),
                        KeyCode::BTN_MIDDLE => Some(Button::Middle),
                        _ => None,
                    };
                    self.buttons.extend(button.map(|b| (b, value != 0)));
                    self.pending.push(event);
                }
                EventSummary::RelativeAxis(..) => self.pending.push(event),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Wall-clock time can jump; the monotonic clock cannot.
fn use_monotonic_clock(device: &Device) -> Result<()> {
    const EVIOCSCLOCKID: libc::c_ulong = 0x4004_45a0;
    let clock: libc::c_int = libc::CLOCK_MONOTONIC;
    // SAFETY: the descriptor is open and `clock` outlives the call.
    let result = unsafe { libc::ioctl(device.as_raw_fd(), EVIOCSCLOCKID as _, &clock) };
    if result != 0 {
        return Err(io::Error::last_os_error()).context("cannot set the event clock");
    }
    Ok(())
}
