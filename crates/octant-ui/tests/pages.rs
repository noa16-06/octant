//! Clicks through the app with a made-up service behind it.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{bail, Result};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use octant_core::profile::MouseId;
use octant_core::stats::Summary;
use octant_core::trainer::Click;
use octant_core::{direction, flick::Flick};
use octant_ipc::{Delay, Request, Response, Session, Snapshot};
use octant_ui::link::Link;
use octant_ui::{theme, App};

#[derive(Default)]
struct Fake {
    now: Option<Snapshot>,
    heard: Vec<Request>,
    /// Clicks the next poll will deliver, and where the cursor is.
    clicks: Vec<Click>,
    cursor: [f64; 2],
    using_profile: bool,
}

#[derive(Clone, Default)]
struct FakeLink(Rc<RefCell<Fake>>);

impl Link for FakeLink {
    fn ask(&mut self, request: Request) -> Result<Response> {
        let mut fake = self.0.borrow_mut();
        let Some(now) = &mut fake.now else {
            bail!("Octant is not running")
        };
        let response = match &request {
            Request::Snapshot => return Ok(Response::Snapshot(Box::new(now.clone()))),
            Request::TrainerPoll { .. } => {
                return Ok(Response::Trainer {
                    position: fake.cursor,
                    clicks: std::mem::take(&mut fake.clicks),
                })
            }
            Request::TrainerUseProfile(on) => {
                fake.using_profile = *on;
                Response::Done
            }
            Request::Profiles => {
                Response::Profiles(vec!["Default".into(), "CS2".into(), "Apex".into()])
            }
            Request::SetEnabled(on) => {
                now.enabled = *on;
                Response::Done
            }
            Request::SaveCalibration { gains, baseline } => {
                (now.calibrated, now.current) = (*gains, *gains);
                now.baseline = Some((**baseline).clone());
                Response::Done
            }
            _ => Response::Done,
        };
        fake.heard.push(request);
        Ok(response)
    }

    fn start(&mut self) -> Result<()> {
        self.0.borrow_mut().now = Some(demo());
        Ok(())
    }
}

/// Example figures, not measurements of a real player.
fn demo() -> Snapshot {
    let summary = |errors: [f64; 8], clean: f64, over: f64, miss: f64| Summary {
        flicks: 184,
        clean,
        over,
        under: 1.0 - clean - over,
        miss,
        by_direction: errors.map(Some),
        flicks_by_direction: [31, 18, 14, 22, 35, 24, 17, 23],
        correction_ms: 138.0,
        total_ms: 391.0,
        peak_mm_s: 920.0,
    };
    let gains = [0.957, 1.021, 1.048, 1.009, 0.968, 0.992, 1.023, 0.982];
    let sessions = [(0.41, 0.083), (0.44, 0.078), (0.47, 0.071)];
    Snapshot {
        enabled: true,
        mouse: Some(MouseId {
            name: "Example Gaming Mouse".into(),
            vendor: 1,
            product: 2,
        }),
        problem: None,
        dpi: 800,
        fine_tuning: true,
        profile: "CS2".into(),
        calibrated: gains,
        current: [0.955, 1.022, 1.05, 1.009, 0.966, 0.993, 1.023, 0.982],
        baseline: Some(summary(
            [0.09, -0.02, -0.11, 0.01, 0.07, 0.02, -0.06, 0.04],
            0.38,
            0.36,
            0.088,
        )),
        uptime_s: 2710,
        clicks: 611,
        reports_per_s: 1000,
        delay_us: Delay {
            typical: 18,
            p99: 49,
        },
        speed_mm_s: 130.0,
        live: summary(
            [0.03, -0.01, -0.04, 0.0, 0.02, 0.01, -0.02, 0.01],
            0.49,
            0.27,
            0.064,
        ),
        recent: (0..60)
            .map(|i| f64::sin(f64::from(i) * 2.4) * 0.09 * f64::cos(f64::from(i) * 0.7))
            .collect(),
        overall: 0.94,
        sessions: sessions
            .iter()
            .zip([3_u64, 2, 1])
            .map(|(&(clean, miss), days)| Session {
                ended: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
                    - days * 100_000,
                profile: "CS2".into(),
                minutes: 47 + days * 11,
                flicks: 420 + days as usize * 37,
                clean,
                miss,
            })
            .collect(),
    }
}

fn open(now: Option<Snapshot>, height: f32) -> (Harness<'static, App>, FakeLink) {
    let link = FakeLink::default();
    link.0.borrow_mut().now = now;
    let app = App::new(Box::new(link.clone()));
    let harness = Harness::builder()
        .with_size([1120.0, height])
        .with_context_setup(theme::apply)
        .build_ui_state(|ui, app: &mut App| app.show(ui), app);
    (harness, link)
}

/// Draws the page into docs/ when the variable is set.
fn picture(harness: &mut Harness<'static, App>, name: &str) {
    if let Some(folder) = std::env::var_os("OCTANT_PICTURES") {
        let path = std::path::PathBuf::from(folder).join(format!("{name}.png"));
        harness.render().unwrap().save(path).unwrap();
    }
}

#[test]
fn every_page_opens() {
    let (mut harness, _) = open(Some(demo()), 1130.0);
    harness.run_steps(3);
    harness.get_by_label("Where your flicks land");
    picture(&mut harness, "live");
    for (page, expected) in [
        ("Calibrate", "Start calibration"),
        ("Profiles", "Sensitivity per direction in CS2"),
        ("Settings", "Find it by moving"),
    ] {
        harness.get_by_label(page).click();
        harness.run_steps(4);
        harness.get_by_label(expected);
        picture(&mut harness, &page.to_lowercase());
    }
}

#[test]
fn starts_the_service_and_switches_it() {
    let (mut harness, link) = open(None, 760.0);
    harness.run_steps(2);
    picture(&mut harness, "stopped");
    harness.get_by_label("Start Octant").click();
    harness.run_steps(2);
    std::thread::sleep(std::time::Duration::from_millis(120));
    harness.run_steps(2);
    harness.get_by_label("Octant on").click();
    harness.run_steps(2);
    assert!(link.0.borrow().heard.contains(&Request::SetEnabled(false)));
}

#[test]
fn a_fresh_start_without_figures_works() {
    let fresh = Snapshot {
        calibrated: [1.0; 8],
        current: [1.0; 8],
        overall: 1.0,
        profile: "Default".into(),
        problem: Some("Move your mouse so Octant can find it".into()),
        dpi: 800,
        ..Default::default()
    };
    let (mut harness, _) = open(Some(fresh), 760.0);
    harness.run_steps(3);
    harness.get_by_label("Calibrate first");
    picture(&mut harness, "fresh");
}

#[test]
fn training_starts_and_escape_ends_it() {
    let (mut harness, link) = open(Some(demo()), 760.0);
    harness.run_steps(2);
    harness.get_by_label("Calibrate").click();
    harness.run_steps(2);
    harness.get_by_label("Start calibration").click();
    harness.run_steps(2);
    std::thread::sleep(std::time::Duration::from_millis(750));
    harness.run_steps(2);
    picture(&mut harness, "training");
    assert!(link.0.borrow().heard.contains(&Request::TrainerBegin));
    harness.key_press(eframe::egui::Key::Escape);
    harness.run_steps(3);
    assert!(link.0.borrow().heard.contains(&Request::TrainerEnd));
    harness.get_by_label("No result");
}

/// How far this made-up player reaches in each direction, compared with the
/// distance they meant to cover.
const REACH: [f64; 8] = [1.08, 1.0, 0.91, 1.0, 1.06, 1.0, 0.95, 1.0];

/// Plays until no target is left. Poor flicks take longer to correct.
fn play(harness: &mut Harness<'static, App>, link: &FakeLink, unsteady: f64) {
    std::thread::sleep(std::time::Duration::from_millis(750));
    harness.run_steps(2);
    let (mut id, mut t_us, mut seed) = (0, 0, 1_u32);
    while let Some(target) = harness.state().target() {
        id += 1;
        assert!(id < 1000, "the training never ends");
        let mut fake = link.0.borrow_mut();
        let start = fake.cursor;
        let way = [target[0] - start[0], target[1] - start[1]];
        let angle = direction::angle(way[0], way[1]);
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let luck = (f64::from(seed >> 16 & 0x7fff) / 32768.0 - 0.5) * unsteady;
        let reach = REACH[direction::nearest(angle)] + luck;
        let gain = if fake.using_profile {
            direction::gain_at(&fake.now.as_ref().unwrap().current, angle)
        } else {
            1.0
        };
        let miss = (reach * gain - 1.0).abs();
        t_us += 450_000 + (miss * 900_000.0) as u64;
        fake.cursor = target;
        fake.clicks.push(Click {
            id,
            t_us,
            position: target,
            flick: (id > 1).then(|| Flick {
                start,
                click: target,
                primary_hand: way.map(|w| w * reach),
                primary_out: way.map(|w| w * reach * gain),
                peak_mm_s: 700.0,
                correction_ms: 80.0 + miss * 900.0,
                total_ms: 350.0,
            }),
        });
        drop(fake);
        harness.run_steps(1);
    }
    harness.run_steps(3);
}

#[test]
fn a_calibration_and_a_blind_test_from_start_to_end() {
    let (mut harness, link) = open(Some(demo()), 860.0);
    harness.run_steps(2);
    harness.get_by_label("Calibrate").click();
    harness.run_steps(2);

    harness.get_by_label("Start calibration").click();
    harness.run_steps(2);
    play(&mut harness, &link, 0.12);
    picture(&mut harness, "calibrated");
    harness.get_by_label("Use this calibration").click();
    harness.run_steps(2);
    let saved = link.0.borrow().heard.iter().rev().find_map(|r| match r {
        Request::SaveCalibration { gains, .. } => Some(*gains),
        _ => None,
    });
    let gains = saved.expect("the calibration is saved");
    // Someone who goes too far to the right needs less there, and so on.
    assert!(
        gains[0] < 0.96 && gains[4] < 0.97 && gains[2] > 1.05 && gains[6] > 1.02,
        "{gains:?}"
    );

    harness.get_by_label("Start blind test").click();
    harness.run_steps(2);
    play(&mut harness, &link, 0.04);
    picture(&mut harness, "tested");
    harness.get_by_label_contains("Octant made you faster");
}

#[test]
fn looking_at_the_profile_page_changes_nothing() {
    let (mut harness, _) = open(Some(demo()), 900.0);
    harness.run_steps(2);
    harness.get_by_label("Profiles").click();
    harness.run_steps(4);
    assert!(harness.query_by_label("Save changes").is_none());
}
