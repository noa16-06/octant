//! Everything that happens next to the mouse loop: finding flicks, keeping
//! figures, fine-tuning, and answering the app.

use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use octant_core::direction::{normalise, MAX_DEVIATION};
use octant_core::flick::{Detector, Report, Sample};
use octant_core::profile::{MouseId, Profile, Settings, DEFAULT_PROFILE};
use octant_core::solve::solve;
use octant_core::stats::Summary;
use octant_core::trainer::Click;
use octant_core::tuner::Tuner;
use octant_input::{now_us, Button, Mouse};
use octant_ipc::{Delay, Request, Response, Session, Snapshot};

use crate::shared::Shared;
use crate::store::Store;

/// Flicks behind the live figures.
const LIVE_FLICKS: usize = 200;
/// Flicks drawn one by one in the app.
const RECENT_FLICKS: usize = 60;
/// Flicks kept for the session as a whole.
const SESSION_FLICKS: usize = 5000;
/// Shorter sessions say too little to be kept.
const MIN_SESSION_FLICKS: usize = 20;
const DELAYS: usize = 2048;
/// Holding left, right and middle this long switches Octant on or off.
const CHORD: Duration = Duration::from_secs(1);
/// If the app disappears during training, normal play resumes after this.
const TRAINER_TIMEOUT: Duration = Duration::from_secs(3);

/// What the mouse loop reports.
pub enum Event {
    Report {
        t_us: u64,
        hand: [i32; 2],
        out: [i32; 2],
        delay_us: u32,
        buttons: [Option<(Button, bool)>; 3],
    },
    Connected(Mouse),
    Problem(String),
}

struct Training {
    use_profile: bool,
    last_poll: Instant,
    clicks: VecDeque<Click>,
}

pub struct Brain {
    shared: Arc<Shared>,
    store: Store,
    pub settings: Settings,
    profile: Profile,
    enabled: bool,
    mouse: Option<MouseId>,
    problem: Option<String>,
    started: Instant,
    detector: Detector,
    tuner: Tuner,
    flicks: VecDeque<Sample>,
    clicks: u64,
    training: Option<Training>,
    delays: VecDeque<u32>,
    reports: u32,
    reports_per_s: u32,
    counting_since: Instant,
    held: [bool; 3],
    chord_since: Option<Instant>,
    sessions: Vec<Session>,
}

impl Brain {
    pub fn new(store: Store, shared: Arc<Shared>) -> Self {
        let mut settings = store.settings();
        let profile = store.profile(&settings.profile).unwrap_or_else(|error| {
            eprintln!("{error:#}; using the default profile");
            store
                .profile(DEFAULT_PROFILE)
                .unwrap_or_else(|_| Profile::new(DEFAULT_PROFILE))
        });
        settings.profile = profile.name.clone();
        let brain = Self {
            detector: Detector::new(settings.dpi),
            sessions: store.sessions(),
            shared,
            store,
            settings,
            profile,
            enabled: true,
            mouse: None,
            problem: None,
            started: Instant::now(),
            tuner: Tuner::default(),
            flicks: VecDeque::new(),
            clicks: 0,
            training: None,
            delays: VecDeque::with_capacity(DELAYS),
            reports: 0,
            reports_per_s: 0,
            counting_since: Instant::now(),
            held: [false; 3],
            chord_since: None,
        };
        brain.publish();
        brain
    }

    /// Hands the current state to the mouse loop.
    fn publish(&self) {
        let active = match &self.training {
            Some(training) => training.use_profile,
            None => self.enabled,
        };
        self.shared.publish(active, &self.profile.current);
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Connected(mouse) => {
                let id = MouseId {
                    name: mouse.name,
                    vendor: mouse.vendor,
                    product: mouse.product,
                };
                if self.settings.mouse.as_ref() != Some(&id) {
                    self.settings.mouse = Some(id.clone());
                    self.save_settings();
                }
                self.mouse = Some(id);
                self.problem = None;
                self.held = [false; 3];
                self.chord_since = None;
            }
            Event::Problem(reason) => {
                self.mouse = None;
                self.problem = Some(reason);
            }
            Event::Report {
                t_us,
                hand,
                out,
                delay_us,
                buttons,
            } => {
                self.reports += 1;
                if self.delays.len() == DELAYS {
                    self.delays.pop_front();
                }
                self.delays.push_back(delay_us);
                if hand != [0; 2] {
                    self.detector.push(Report {
                        t_us,
                        hand: hand.map(f64::from),
                        out: out.map(f64::from),
                    });
                }
                for (button, pressed) in buttons.into_iter().flatten() {
                    self.button(button, pressed, t_us);
                }
            }
        }
    }

    fn button(&mut self, button: Button, pressed: bool, t_us: u64) {
        self.held[button as usize] = pressed;
        self.chord_since = self.held.iter().all(|h| *h).then(Instant::now);
        if button != Button::Left || !pressed {
            return;
        }
        if let Some(training) = &mut self.training {
            self.clicks += 1;
            training.clicks.push_back(Click {
                id: self.clicks,
                t_us,
                position: self.detector.position(),
                flick: self.detector.click(t_us),
            });
            if training.clicks.len() > 64 {
                training.clicks.pop_front();
            }
            return;
        }
        // Only learn while Octant is on, so desktop clicks stay out of it.
        if !self.enabled {
            return;
        }
        self.clicks += 1;
        let Some(sample) = self.detector.click(t_us).and_then(|f| f.against(f.click)) else {
            return;
        };
        if self.flicks.len() == SESSION_FLICKS {
            self.flicks.pop_front();
        }
        self.flicks.push_back(sample);
        if !self.settings.fine_tuning {
            return;
        }
        if let Some(gains) = self
            .tuner
            .add(sample, &self.profile.calibrated, &self.profile.current)
        {
            self.profile.current = gains;
            self.publish();
            self.save_profile();
        }
    }

    /// Runs about ten times a second.
    pub fn tick(&mut self) {
        let elapsed = self.counting_since.elapsed();
        if elapsed >= Duration::from_secs(1) {
            self.reports_per_s = (f64::from(self.reports) / elapsed.as_secs_f64()).round() as u32;
            self.reports = 0;
            self.counting_since = Instant::now();
        }
        if self
            .chord_since
            .is_some_and(|since| since.elapsed() >= CHORD)
        {
            self.chord_since = None;
            self.set_enabled(!self.enabled);
        }
        if self
            .training
            .as_ref()
            .is_some_and(|t| t.last_poll.elapsed() > TRAINER_TIMEOUT)
        {
            self.training = None;
            self.publish();
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.publish();
    }

    fn save_settings(&self) {
        if let Err(error) = self.store.save_settings(&self.settings) {
            eprintln!("{error:#}");
        }
    }

    fn save_profile(&self) {
        if let Err(error) = self.store.save_profile(&self.profile) {
            eprintln!("{error:#}");
        }
    }

    fn switch_profile(&mut self, profile: Profile) {
        self.finish_session();
        self.settings.profile = profile.name.clone();
        self.profile = profile;
        self.tuner = Tuner::default();
        self.save_settings();
        self.publish();
    }

    /// New gains make the old flicks meaningless for fine-tuning.
    fn set_gains(&mut self, gains: octant_core::Gains) {
        self.profile.calibrated = normalise(gains, MAX_DEVIATION);
        self.profile.current = self.profile.calibrated;
        self.tuner = Tuner::default();
        self.publish();
    }

    /// Writes down the session so far and starts a new one.
    pub fn finish_session(&mut self) {
        if self.flicks.len() >= MIN_SESSION_FLICKS {
            let summary = Summary::new(&self.flicks);
            let session = Session {
                ended: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs()),
                profile: self.profile.name.clone(),
                minutes: self.started.elapsed().as_secs() / 60,
                flicks: summary.flicks,
                clean: summary.clean,
                miss: summary.miss,
            };
            if let Err(error) = self.store.add_session(&session) {
                eprintln!("{error:#}");
            }
            self.sessions = self.store.sessions();
        }
        self.flicks.clear();
        self.clicks = 0;
        self.started = Instant::now();
    }

    pub fn answer(&mut self, request: Request) -> Response {
        self.try_answer(request)
            .unwrap_or_else(|error| Response::Failed(format!("{error:#}")))
    }

    fn try_answer(&mut self, request: Request) -> Result<Response> {
        match request {
            Request::Snapshot => return Ok(Response::Snapshot(Box::new(self.snapshot()))),
            Request::SetEnabled(enabled) => self.set_enabled(enabled),
            Request::Toggle => self.set_enabled(!self.enabled),
            Request::SetFineTuning(on) => {
                self.settings.fine_tuning = on;
                self.store.save_settings(&self.settings)?;
            }
            Request::ResetFineTuning => {
                self.set_gains(self.profile.calibrated);
                self.store.save_profile(&self.profile)?;
            }
            Request::SetDpi(dpi) => {
                anyhow::ensure!(
                    (50..=50_000).contains(&dpi),
                    "DPI must be between 50 and 50000"
                );
                self.settings.dpi = dpi;
                self.detector.set_dpi(dpi);
                self.store.save_settings(&self.settings)?;
            }
            Request::SetMouse(mouse) => {
                self.settings.mouse = mouse;
                self.store.save_settings(&self.settings)?;
                self.shared.reopen.store(true, Relaxed);
            }
            // Looking for mice takes a while, so the server does it unlocked.
            Request::Mice => unreachable!("answered by the server"),
            Request::Profiles => return Ok(Response::Profiles(self.store.profiles())),
            Request::SelectProfile(name) => {
                let profile = self.store.profile(&name)?;
                self.switch_profile(profile);
            }
            Request::CreateProfile(name) => {
                let profile = self.store.create_profile(&name)?;
                self.switch_profile(profile);
            }
            Request::DeleteProfile(name) => {
                self.store.delete_profile(&name)?;
                if self.profile.name == name {
                    let profile = self.store.profile(DEFAULT_PROFILE)?;
                    self.switch_profile(profile);
                }
            }
            Request::SetGains(gains) => {
                self.set_gains(gains);
                self.store.save_profile(&self.profile)?;
            }
            Request::SaveCalibration { gains, baseline } => {
                self.finish_session();
                self.set_gains(gains);
                self.profile.baseline = Some(baseline);
                self.store.save_profile(&self.profile)?;
            }
            Request::TrainerBegin => {
                self.training = Some(Training {
                    use_profile: false,
                    last_poll: Instant::now(),
                    clicks: VecDeque::new(),
                });
                self.publish();
            }
            Request::TrainerUseProfile(on) => {
                if let Some(training) = &mut self.training {
                    training.use_profile = on;
                    self.publish();
                }
            }
            Request::TrainerPoll { after } => {
                let training = self
                    .training
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("no training is running"))?;
                training.last_poll = Instant::now();
                return Ok(Response::Trainer {
                    position: self.detector.position(),
                    clicks: training
                        .clicks
                        .iter()
                        .filter(|c| c.id > after)
                        .copied()
                        .collect(),
                });
            }
            Request::TrainerEnd => {
                self.training = None;
                self.publish();
            }
            Request::Quit => self.shared.stop.store(true, Relaxed),
        }
        Ok(Response::Done)
    }

    fn snapshot(&self) -> Snapshot {
        let first = self.flicks.len().saturating_sub(LIVE_FLICKS);
        let live = || self.flicks.iter().skip(first);
        let mut delays: Vec<u32> = self.delays.iter().copied().collect();
        delays.sort_unstable();
        let delay = |share: f64| {
            delays
                .get((delays.len() as f64 * share) as usize)
                .copied()
                .unwrap_or(0)
        };
        Snapshot {
            enabled: self.enabled,
            mouse: self.mouse.clone(),
            problem: self.problem.clone(),
            dpi: self.settings.dpi,
            fine_tuning: self.settings.fine_tuning,
            profile: self.profile.name.clone(),
            calibrated: self.profile.calibrated,
            current: self.profile.current,
            baseline: self.profile.baseline.clone(),
            uptime_s: self.started.elapsed().as_secs(),
            clicks: self.clicks,
            reports_per_s: self.reports_per_s,
            delay_us: Delay {
                typical: delay(0.5),
                p99: delay(0.99),
            },
            speed_mm_s: self.detector.speed(now_us()),
            live: Summary::new(live()),
            recent: self
                .flicks
                .iter()
                .skip(self.flicks.len().saturating_sub(RECENT_FLICKS))
                .map(|s| s.error)
                .collect(),
            overall: solve(live(), MAX_DEVIATION).overall,
            sessions: self.sessions.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brain(name: &str) -> (Brain, std::path::PathBuf) {
        let folder = std::env::temp_dir().join(format!("octant-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let store = Store::at(folder.join("config"), folder.join("data")).unwrap();
        (Brain::new(store, Arc::new(Shared::new())), folder)
    }

    const BIASED: octant_core::Gains = [0.95, 1.0, 1.05, 1.0, 0.95, 1.0, 1.05, 1.0];

    #[test]
    fn calibration_survives_a_restart() {
        let (mut first, folder) = brain("restart");
        assert_eq!(
            first.answer(Request::CreateProfile("CS2".into())),
            Response::Done
        );
        let saved = first.answer(Request::SaveCalibration {
            gains: BIASED,
            baseline: Summary::default(),
        });
        assert_eq!(saved, Response::Done);
        let store = Store::at(folder.join("config"), folder.join("data")).unwrap();
        let second = Brain::new(store, Arc::new(Shared::new()));
        let snapshot = second.snapshot();
        assert_eq!(snapshot.profile, "CS2");
        assert!((snapshot.current[2] - 1.05).abs() < 1e-9);
        assert!(snapshot.baseline.is_some());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn training_overrules_the_switch_and_ends_cleanly() {
        let (mut brain, folder) = brain("training");
        brain.answer(Request::SetGains(BIASED));
        assert!(brain.shared.gains().is_some());
        brain.answer(Request::TrainerBegin);
        assert!(
            brain.shared.gains().is_none(),
            "calibration measures without gains"
        );
        brain.answer(Request::TrainerUseProfile(true));
        assert!(brain.shared.gains().is_some());
        brain.answer(Request::TrainerEnd);
        brain.answer(Request::SetEnabled(false));
        assert!(brain.shared.gains().is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn refuses_bad_requests() {
        let (mut brain, folder) = brain("bad");
        for request in [
            Request::CreateProfile("../evil".into()),
            Request::CreateProfile(DEFAULT_PROFILE.into()),
            Request::DeleteProfile(DEFAULT_PROFILE.into()),
            Request::SelectProfile("missing".into()),
            Request::SetDpi(0),
            Request::TrainerPoll { after: 0 },
        ] {
            assert!(
                matches!(brain.answer(request.clone()), Response::Failed(_)),
                "{request:?}"
            );
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
