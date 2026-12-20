//! The target trainer: calibration and the blind test.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, pos2, vec2, Align2, CursorGrab, FontId, Key, RichText, Sense, Stroke, Ui, ViewportCommand,
};
use octant_core::direction::MAX_DEVIATION;
use octant_core::solve::{solve, Solution};
use octant_core::trainer::{Mode, Score, Trainer};
use octant_core::{Vec2, NEUTRAL};
use octant_ipc::{Request, Response, Snapshot};

use crate::theme::{card, BACKGROUND, LINE, MUTED, TEXT, WITH, WITHOUT};
use crate::widgets::{directions, legend, percent, primary, signed, title, Series};
use crate::Service;

const CALIBRATION_ROUNDS: usize = 5;
const BLIND_ROUNDS: usize = 2;
const TARGET_RADIUS: f32 = 13.0;
/// Time for the window to become full screen.
const SETTLE: Duration = Duration::from_millis(700);

pub struct Calibrate {
    stage: Stage,
    /// How far the cursor moves in the trainer, compared with 800 DPI where
    /// one count is one point.
    speed: f64,
}

enum Stage {
    Idle,
    Training(Box<Session>),
    Calibrated(Box<Calibration>),
    Tested(Box<Comparison>),
    /// The run ended without a result, for this reason.
    Stopped(String),
}

/// Result of a calibration.
struct Calibration {
    solution: Solution,
    score: Score,
    saved: bool,
}

/// Both halves of a blind test.
struct Comparison {
    with: Score,
    without: Score,
}

struct Session {
    mode: Mode,
    began: Instant,
    /// Counts per point on the screen.
    scale: f64,
    position: Vec2,
    home: Vec2,
    last_click: u64,
    using_profile: bool,
    trainer: Option<Trainer>,
    /// Recent clicks, to show hits and misses for a moment.
    flash: Option<(Instant, bool)>,
}

impl Default for Calibrate {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            speed: 1.0,
        }
    }
}

impl Calibrate {
    pub fn is_training(&self) -> bool {
        matches!(self.stage, Stage::Training(_))
    }

    pub fn target(&self) -> Option<Vec2> {
        match &self.stage {
            Stage::Training(session) => session.trainer.as_ref()?.target(),
            _ => None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, now: &Snapshot, service: &mut Service) {
        let mut start = None;
        let ready = now.mouse.is_some();
        let has_profile = now.current != NEUTRAL;

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(
                ui,
                "Calibrate",
                "Click the targets as fast as you would in a game. Octant is off meanwhile, so it sees how you really aim.",
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Cursor speed");
                ui.add(egui::Slider::new(&mut self.speed, 0.2..=4.0).logarithmic(true).fixed_decimals(2));
                ui.label(
                    RichText::new(format!("make it feel like your game; your mouse is set to {} DPI", now.dpi))
                        .small()
                        .color(MUTED),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(ready, |ui| {
                    if primary(ui, "Start calibration").clicked() {
                        start = Some(Mode::Calibrate);
                    }
                });
                ui.label(RichText::new("160 targets, about 3 minutes").small().color(MUTED));
            });
        });

        self.result(ui, service, &mut start);

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(
                ui,
                "Blind test",
                "Does the profile really help you? Octant switches on and off at random without telling you, then compares.",
            );
            ui.horizontal(|ui| {
                if ui.add_enabled(ready && has_profile, egui::Button::new("Start blind test")).clicked() {
                    start = Some(Mode::BlindTest);
                }
                let note = if has_profile { "128 targets, about 2 minutes" } else { "Calibrate first" };
                ui.label(RichText::new(note).small().color(MUTED));
            });
        });

        if let Some(mode) = start {
            self.begin(ui, mode, now.dpi, service);
        }
    }

    fn result(&mut self, ui: &mut Ui, service: &mut Service, start: &mut Option<Mode>) {
        match &mut self.stage {
            Stage::Idle | Stage::Training(_) => {}
            Stage::Stopped(reason) => {
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    title(ui, "No result", reason);
                });
            }
            Stage::Calibrated(result) => {
                let Calibration {
                    solution,
                    score,
                    saved,
                } = &mut **result;
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    title(ui, "Your aim", "On the bright ring is exact. Outside is too far, inside too short.");
                    ui.horizontal_top(|ui| {
                        directions(ui, 330.0, &[Series { name: "Without Octant", color: WITHOUT, summary: &score.summary }]);
                        ui.add_space(16.0);
                        ui.vertical(|ui| {
                            ui.add_space(14.0);
                            egui::Grid::new("new gains").num_columns(2).spacing([30.0, 6.0]).show(ui, |ui| {
                                ui.label(RichText::new("Direction").small().color(MUTED));
                                ui.label(RichText::new("New sensitivity").small().color(MUTED));
                                ui.end_row();
                                for (name, gain) in octant_core::NAMES.iter().zip(solution.gains) {
                                    ui.label(*name);
                                    ui.label(signed(gain - 1.0));
                                    ui.end_row();
                                }
                            });
                            ui.add_space(8.0);
                            let change = solution.gains.iter().map(|g| (g - 1.0).abs()).fold(0.0, f64::max);
                            if change < 0.01 {
                                ui.label("Your aim is already even. There is little for Octant to correct.");
                            }
                            if *saved {
                                ui.label("Saved. Octant now uses it.");
                                if ui.button("Check it with the blind test").clicked() {
                                    *start = Some(Mode::BlindTest);
                                }
                            } else if primary(ui, "Use this calibration").clicked() {
                                *saved = service.tell(Request::SaveCalibration {
                                    gains: solution.gains,
                                    baseline: Box::new(score.summary.clone()),
                                });
                            }
                        });
                    });
                });
            }
            Stage::Tested(scores) => {
                let Comparison { with, without } = &**scores;
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    title(
                        ui,
                        &verdict(with, without),
                        "Best judged from several tests on different days.",
                    );
                    ui.horizontal_top(|ui| {
                        let series = [
                            Series {
                                name: "With Octant",
                                color: WITH,
                                summary: &with.summary,
                            },
                            Series {
                                name: "Without Octant",
                                color: WITHOUT,
                                summary: &without.summary,
                            },
                        ];
                        ui.vertical(|ui| {
                            directions(ui, 330.0, &series);
                            legend(ui, &series);
                        });
                        ui.add_space(16.0);
                        ui.vertical(|ui| {
                            ui.add_space(14.0);
                            comparison(ui, with, without);
                        });
                    });
                });
            }
        }
    }

    fn begin(&mut self, ui: &Ui, mode: Mode, dpi: u32, service: &mut Service) {
        if !service.tell(Request::TrainerBegin) {
            return;
        }
        // X11 cannot lock the cursor in place, only keep it in the window.
        let grab = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            CursorGrab::Locked
        } else {
            CursorGrab::Confined
        };
        for command in [
            ViewportCommand::Fullscreen(true),
            ViewportCommand::CursorVisible(false),
            ViewportCommand::CursorGrab(grab),
        ] {
            ui.ctx().send_viewport_cmd(command);
        }
        self.stage = Stage::Training(Box::new(Session {
            mode,
            began: Instant::now(),
            scale: f64::from(dpi) / 800.0 / self.speed,
            position: [0.0; 2],
            home: [0.0; 2],
            last_click: 0,
            using_profile: false,
            trainer: None,
            flash: None,
        }));
    }

    /// Fills the screen with targets until the run is over.
    pub fn training(&mut self, ui: &mut Ui, service: &mut Service) {
        let Stage::Training(session) = &mut self.stage else {
            return;
        };
        ui.ctx().request_repaint();
        let next = if ui.input(|i| i.key_pressed(Key::Escape)) {
            Some(Stage::Stopped(
                "You ended the run early, so nothing was changed.".to_owned(),
            ))
        } else {
            session.step(ui, service)
        };
        let Some(next) = next else { return };
        service.tell(Request::TrainerEnd);
        for command in [
            ViewportCommand::CursorGrab(CursorGrab::None),
            ViewportCommand::CursorVisible(true),
            ViewportCommand::Fullscreen(false),
        ] {
            ui.ctx().send_viewport_cmd(command);
        }
        self.stage = next;
    }
}

impl Session {
    /// One frame. Returns the result once the last target is hit.
    fn step(&mut self, ui: &mut Ui, service: &mut Service) -> Option<Stage> {
        let rect = ui.max_rect();
        let Some(Response::Trainer { position, clicks }) = service.ask(Request::TrainerPoll {
            after: self.last_click,
        }) else {
            return Some(Stage::Stopped(
                "The connection to Octant was lost.".to_owned(),
            ));
        };
        self.position = position;

        let settled = self.began.elapsed() >= SETTLE;
        if self.trainer.is_none() && settled {
            self.home = position;
            let reach = f64::from(rect.width().min(rect.height())) / 2.0 - 40.0;
            let rounds = match self.mode {
                Mode::Calibrate => CALIBRATION_ROUNDS,
                Mode::BlindTest => BLIND_ROUNDS,
            };
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64);
            self.trainer = Some(Trainer::new(
                self.mode,
                self.home,
                reach * self.scale,
                f64::from(TARGET_RADIUS) * self.scale,
                rounds,
                seed,
            ));
        }
        for click in &clicks {
            self.last_click = click.id;
            if let Some(trainer) = &mut self.trainer {
                let hit = trainer.click(click);
                self.flash = Some((Instant::now(), hit));
            }
        }
        if let Some(trainer) = &self.trainer {
            if trainer.target().is_none() {
                return Some(finish(trainer));
            }
            if trainer.with_profile() != self.using_profile {
                self.using_profile = trainer.with_profile();
                service.tell(Request::TrainerUseProfile(self.using_profile));
            }
        }
        self.draw(ui, rect);
        None
    }

    fn draw(&self, ui: &mut Ui, rect: egui::Rect) {
        ui.allocate_rect(rect, Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, BACKGROUND);
        let place = |v: Vec2| {
            rect.center()
                + vec2(
                    ((v[0] - self.home[0]) / self.scale) as f32,
                    ((v[1] - self.home[1]) / self.scale) as f32,
                )
        };
        let hint = |y: f32, text: &str, size: f32| {
            painter.text(
                pos2(rect.center().x, y),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(size),
                MUTED,
            );
        };

        if let Some(trainer) = &self.trainer {
            if trainer.progress() == 0.0 {
                hint(
                    rect.top() + 60.0,
                    "Click the dot, then each new one. Be as fast as you would in a game.",
                    18.0,
                );
            }
            let bar = egui::Rect::from_min_size(rect.left_top(), vec2(rect.width(), 4.0));
            painter.rect_filled(bar, 0.0, LINE);
            let done = vec2(rect.width() * trainer.progress() as f32, 4.0);
            painter.rect_filled(egui::Rect::from_min_size(rect.left_top(), done), 0.0, WITH);
            if let Some(target) = trainer.target() {
                let radius = (trainer.radius() / self.scale) as f32;
                painter.circle_filled(place(target), radius, WITH);
                painter.circle_filled(place(target), 2.5, TEXT);
            }
        }
        hint(rect.bottom() - 24.0, "Esc ends the run", 13.0);

        let cursor = place(self.position);
        let missed = self
            .flash
            .is_some_and(|(at, hit)| !hit && at.elapsed() < Duration::from_millis(150));
        let stroke = Stroke::new(2.0, if missed { WITHOUT } else { TEXT });
        for direction in [
            vec2(1.0, 0.0),
            vec2(-1.0, 0.0),
            vec2(0.0, 1.0),
            vec2(0.0, -1.0),
        ] {
            painter.line_segment(
                [cursor + direction * 4.0, cursor + direction * 11.0],
                stroke,
            );
        }
    }
}

fn finish(trainer: &Trainer) -> Stage {
    match trainer.mode() {
        Mode::Calibrate => {
            let score = trainer.score(false);
            // Most clicks must have come from a clear flick, or the result
            // would rest on a handful of them.
            if score.summary.flicks * 2 < score.targets {
                return Stage::Stopped(format!(
                    "Only {} of {} clicks followed a clear flick. Check the DPI in the settings, and move quickly and then stop before you click.",
                    score.summary.flicks, score.targets
                ));
            }
            Stage::Calibrated(Box::new(Calibration {
                solution: solve(trainer.samples(), MAX_DEVIATION),
                score,
                saved: false,
            }))
        }
        Mode::BlindTest => Stage::Tested(Box::new(Comparison {
            with: trainer.score(true),
            without: trainer.score(false),
        })),
    }
}

/// Claims a difference only where it is at least twice its own uncertainty.
fn verdict(with: &Score, without: &Score) -> String {
    let gain = without.time_ms - with.time_ms;
    let doubt = 2.0 * with.time_error_ms.hypot(without.time_error_ms);
    if gain > doubt {
        format!("Octant made you faster: {gain:.0} ms per target (± {doubt:.0})")
    } else if -gain > doubt {
        format!(
            "Octant made you slower: {:.0} ms per target (± {doubt:.0})",
            -gain
        )
    } else {
        format!("No clear difference: {gain:+.0} ms per target is within the usual ± {doubt:.0}")
    }
}

fn comparison(ui: &mut Ui, with: &Score, without: &Score) {
    egui::Grid::new("comparison")
        .num_columns(3)
        .spacing([28.0, 8.0])
        .show(ui, |ui| {
            for name in ["", "With", "Without"] {
                ui.label(RichText::new(name).small().color(MUTED));
            }
            ui.end_row();
            type Show = fn(&Score) -> String;
            let rows: [(&str, Show); 5] = [
                ("Time per target", |s| format!("{:.0} ms", s.time_ms)),
                ("Hit on first click", |s| percent(s.first_try)),
                ("Clean flicks", |s| percent(s.summary.clean)),
                ("Typical miss", |s| {
                    signed(s.summary.miss).trim_start_matches('+').to_owned()
                }),
                ("Correction time", |s| {
                    format!("{:.0} ms", s.summary.correction_ms)
                }),
            ];
            for (name, value) in rows {
                ui.label(RichText::new(name).color(MUTED));
                ui.label(RichText::new(value(with)).strong());
                ui.label(value(without));
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use octant_core::stats::Summary;

    fn score(time_ms: f64) -> Score {
        Score {
            summary: Summary::default(),
            targets: 64,
            time_ms,
            time_error_ms: 10.0,
            first_try: 0.9,
        }
    }

    #[test]
    fn only_clear_differences_are_called_one() {
        assert!(verdict(&score(600.0), &score(650.0)).starts_with("Octant made you faster: 50 ms"));
        assert!(verdict(&score(650.0), &score(600.0)).starts_with("Octant made you slower: 50 ms"));
        assert!(verdict(&score(600.0), &score(620.0)).starts_with("No clear difference"));
    }
}
