//! Runs the real service against a made-up mouse, through the kernel.
//!
//! Needs access to /dev/uinput and to new input devices, so it only runs when
//! asked for: cargo test -p octant-daemon --test end_to_end -- --ignored
//!
//! The service grabs the made-up mouse and this test grabs the service's
//! output before anything is sent, so the desktop never sees the test's clicks.

use std::io::{BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, Device, EventType, InputEvent, KeyCode, RelativeAxisCode};
use octant_ipc::{receive, send, Request, Response, Snapshot};

const SOURCE: &str = "Octant Test Mouse";

struct Rig {
    folder: PathBuf,
    daemon: Child,
    source: VirtualDevice,
    /// Read all the time: the kernel only keeps a few dozen events.
    output: Receiver<InputEvent>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn find(name: &str) -> Option<Device> {
    evdev::enumerate()
        .map(|(_, d)| d)
        .find(|d| d.name() == Some(name))
}

impl Rig {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("octant-e2e-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("config/octant")).unwrap();
        std::fs::create_dir_all(folder.join("run")).unwrap();

        let keys: AttributeSet<KeyCode> = [
            KeyCode::BTN_LEFT,
            KeyCode::BTN_RIGHT,
            KeyCode::BTN_MIDDLE,
            KeyCode::BTN_SIDE,
        ]
        .into_iter()
        .collect();
        let axes: AttributeSet<RelativeAxisCode> = [
            RelativeAxisCode::REL_X,
            RelativeAxisCode::REL_Y,
            RelativeAxisCode::REL_WHEEL,
        ]
        .into_iter()
        .collect();
        let source = VirtualDevice::builder()
            .unwrap()
            .name(SOURCE)
            .with_keys(&keys)
            .unwrap()
            .with_relative_axes(&axes)
            .unwrap()
            .build()
            .unwrap();
        let seen = wait_for("the test mouse", || find(SOURCE));
        let id = seen.input_id();
        let mut settings =
            std::fs::File::create(folder.join("config/octant/settings.json")).unwrap();
        write!(
            settings,
            r#"{{"mouse":{{"name":"{SOURCE}","vendor":{},"product":{}}},"fine_tuning":false}}"#,
            id.vendor(),
            id.product()
        )
        .unwrap();
        drop(seen);

        assert!(
            find(octant_input::VIRTUAL_NAME).is_none(),
            "stop Octant before running this test"
        );
        let daemon = Command::new(env!("CARGO_BIN_EXE_octantd"))
            .env("XDG_RUNTIME_DIR", folder.join("run"))
            .env("XDG_CONFIG_HOME", folder.join("config"))
            .env("XDG_DATA_HOME", folder.join("data"))
            .spawn()
            .unwrap();
        let mut output = wait_for("the virtual mouse", || find(octant_input::VIRTUAL_NAME));
        output
            .grab()
            .expect("grab the output so the desktop sees nothing");
        let (sender, received) = channel();
        std::thread::spawn(move || {
            while let Ok(events) = output.fetch_events() {
                for event in events {
                    let _ = sender.send(event);
                }
            }
        });
        let mut rig = Self {
            folder,
            daemon,
            source,
            output: received,
        };
        wait_for("the connection", || rig.try_snapshot()?.mouse);
        rig
    }

    fn connect(&self) -> Option<UnixStream> {
        UnixStream::connect(self.folder.join("run/octant.sock")).ok()
    }

    fn ask(&self, request: Request) -> Response {
        let mut stream = self.connect().unwrap();
        send(&mut stream, &request).unwrap();
        receive(&mut BufReader::new(stream)).unwrap().unwrap()
    }

    fn try_snapshot(&mut self) -> Option<Snapshot> {
        self.connect()?;
        match self.ask(Request::Snapshot) {
            Response::Snapshot(snapshot) => Some(*snapshot),
            other => panic!("{other:?}"),
        }
    }

    fn emit(&mut self, kind: EventType, code: u16, value: i32) {
        self.source
            .emit(&[InputEvent::new(kind.0, code, value)])
            .unwrap();
    }

    /// Moves smoothly, one report per millisecond.
    fn glide(&mut self, x: f64, y: f64, ms: u32) {
        let mut sent = [0.0; 2];
        for step in 1..=ms {
            let t = f64::from(step) / f64::from(ms);
            let share = t.powi(3) * (10.0 - 15.0 * t + 6.0 * t * t);
            let delta = [(x * share - sent[0]).round(), (y * share - sent[1]).round()];
            sent = [sent[0] + delta[0], sent[1] + delta[1]];
            let events: Vec<InputEvent> = [
                (RelativeAxisCode::REL_X, delta[0]),
                (RelativeAxisCode::REL_Y, delta[1]),
            ]
            .into_iter()
            .filter(|(_, v)| *v != 0.0)
            .map(|(axis, v)| InputEvent::new(EventType::RELATIVE.0, axis.0, v as i32))
            .collect();
            if !events.is_empty() {
                self.source.emit(&events).unwrap();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Everything that came out: movement and all other events.
    fn received(&mut self) -> ([i32; 2], Vec<(u16, u16, i32)>) {
        std::thread::sleep(Duration::from_millis(50));
        let (mut moved, mut rest) = ([0; 2], Vec::new());
        for event in self.output.try_iter() {
            match (event.event_type(), event.code()) {
                (EventType::RELATIVE, 0) => moved[0] += event.value(),
                (EventType::RELATIVE, 1) => moved[1] += event.value(),
                (EventType::SYNCHRONIZATION, _) => {}
                (kind, code) => rest.push((kind.0, code, event.value())),
            }
        }
        (moved, rest)
    }
}

#[test]
#[ignore = "needs /dev/uinput"]
fn carries_a_mouse_from_end_to_end() {
    let mut rig = Rig::new();

    // Neutral: everything passes unchanged, buttons and wheel included.
    rig.glide(333.0, -127.0, 100);
    rig.emit(EventType::KEY, KeyCode::BTN_SIDE.0, 1);
    rig.emit(EventType::KEY, KeyCode::BTN_SIDE.0, 0);
    rig.emit(EventType::RELATIVE, RelativeAxisCode::REL_WHEEL.0, -1);
    let side = KeyCode::BTN_SIDE.0;
    assert_eq!(
        rig.received(),
        ([333, -127], vec![(1, side, 1), (1, side, 0), (2, 8, -1)])
    );

    // Scaled: right is slower, left is faster.
    let gains = [0.9, 1.0, 1.0, 1.0, 1.1, 1.0, 1.0, 1.0];
    assert_eq!(rig.ask(Request::SetGains(gains)), Response::Done);
    rig.glide(1000.0, 0.0, 150);
    let right = rig.received().0;
    assert!((right[0] - 900).abs() <= 2 && right[1] == 0, "{right:?}");
    std::thread::sleep(Duration::from_millis(100));
    rig.glide(-1000.0, 0.0, 150);
    let left = rig.received().0;
    assert!((left[0] + 1100).abs() <= 2, "{left:?}");

    // Off: unchanged again.
    rig.ask(Request::SetEnabled(false));
    rig.glide(1000.0, 0.0, 150);
    assert_eq!(rig.received().0, [1000, 0]);

    // A flick that overshoots by a tenth is measured as such.
    rig.ask(Request::SetGains([1.0; 8]));
    rig.ask(Request::SetEnabled(true));
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(300));
        rig.glide(0.0, 440.0, 160);
        rig.glide(0.0, -40.0, 120);
        std::thread::sleep(Duration::from_millis(60));
        rig.emit(EventType::KEY, KeyCode::BTN_LEFT.0, 1);
        rig.emit(EventType::KEY, KeyCode::BTN_LEFT.0, 0);
    }
    std::thread::sleep(Duration::from_millis(100));
    let seen = rig.try_snapshot().unwrap();
    assert_eq!((seen.clicks, seen.live.flicks), (3, 3));
    let down = seen.live.by_direction[6].unwrap();
    assert!((down - 0.1).abs() < 0.04, "{down}");
    println!(
        "delay: typical {} µs, 99% {} µs",
        seen.delay_us.typical, seen.delay_us.p99
    );

    // Holding all three buttons for a second switches Octant off.
    for code in [KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE] {
        rig.emit(EventType::KEY, code.0, 1);
    }
    std::thread::sleep(Duration::from_millis(1300));
    assert!(!rig.try_snapshot().unwrap().enabled);

    // Even when killed outright, the real mouse is free again at once.
    let mut real = find(SOURCE).unwrap();
    assert!(real.grab().is_err(), "the service should hold the mouse");
    rig.daemon.kill().unwrap();
    rig.daemon.wait().unwrap();
    real.grab().expect("the mouse should be free again");
    wait_for("the virtual mouse to go", || {
        find(octant_input::VIRTUAL_NAME).is_none().then_some(())
    });
}
