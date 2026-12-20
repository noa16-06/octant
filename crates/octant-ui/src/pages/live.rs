//! What is happening right now, while you play.

use eframe::egui::{self, RichText, Ui};
use octant_ipc::{Request, Snapshot};

use crate::theme::{card, MUTED, WITH, WITHOUT};
use crate::widgets::{
    balance, directions, flicks, legend, percent, primary, signed, switch, tile, title, Series,
};
use crate::{Page, Service};

/// With fewer flicks than this, the figures jump around too much to judge.
const ENOUGH: usize = 40;

pub fn show(ui: &mut Ui, now: &Snapshot, service: &mut Service, page: &mut Page) {
    if now.baseline.is_none() {
        card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    title(
                        ui,
                        "Calibrate first",
                        "Three minutes of target practice show Octant how you aim.",
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, "Calibrate").clicked() {
                        *page = Page::Calibrate;
                    }
                });
            });
        });
    }

    let live = &now.live;
    let wide = ui.available_width();
    ui.horizontal_top(|ui| {
        let left = (wide * 0.5).min(430.0);
        ui.allocate_ui_with_layout(
            egui::vec2(left, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                card().show(ui, |ui| {
                    ui.set_width(left - 38.0);
                    title(
                        ui,
                        "Where your flicks land",
                        "On the bright ring is exact. Outside is too far, inside too short.",
                    );
                    let mut series = vec![Series {
                        name: "This session",
                        color: WITH,
                        summary: live,
                    }];
                    if let Some(baseline) = &now.baseline {
                        series.push(Series {
                            name: "Calibration, without Octant",
                            color: WITHOUT,
                            summary: baseline,
                        });
                    }
                    ui.vertical_centered(|ui| directions(ui, left - 50.0, &series));
                    if series.len() > 1 {
                        legend(ui, &series);
                    }
                });
            },
        );
        ui.vertical(|ui| {
            let some = |text: String| {
                if live.flicks == 0 {
                    "–".to_owned()
                } else {
                    text
                }
            };
            let tiles = [
                (
                    "Clean flicks",
                    some(percent(live.clean)),
                    "landed within 5% of the target",
                ),
                (
                    "Typical miss",
                    some(percent(live.miss)),
                    "of the flick distance",
                ),
                (
                    "Correction time",
                    some(format!("{:.0} ms", live.correction_ms)),
                    "from landing to the click",
                ),
                (
                    "Flick speed",
                    some(format!("{:.1} m/s", live.peak_mm_s / 1000.0)),
                    "fastest hand speed",
                ),
                ("Flicks", live.flicks.to_string(), "the latest 200 count"),
                (
                    "Added delay",
                    format!("{:.2} ms", f64::from(now.delay_us.typical) / 1000.0),
                    "per mouse report",
                ),
            ];
            for row in tiles.chunks(2) {
                ui.columns(2, |columns| {
                    for (ui, (name, value, detail)) in columns.iter_mut().zip(row) {
                        tile(ui, name, value, detail);
                    }
                });
            }
            card().inner_margin(14).show(ui, |ui| balance(ui, live));
        });
    });

    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        title(ui, "Latest flicks", "");
        flicks(ui, 110.0, &now.recent);
        ui.label(
            RichText::new(
                "In a game Octant cannot see your target. It takes the spot where you clicked as the target, so these are estimates.",
            )
            .small()
            .color(MUTED),
        );
    });

    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                title(ui, "Fine-tuning while you play", "At most 0.5% per step and never more than 5% from your calibration.");
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if switch(ui, now.fine_tuning, "Fine-tuning while you play").changed() {
                    service.tell(Request::SetFineTuning(!now.fine_tuning));
                }
            });
        });
        let off = now.overall - 1.0;
        if live.flicks >= ENOUGH && off.abs() >= 0.04 {
            ui.label(format!(
                "You tend to go {} in every direction. An in-game sensitivity about {} may suit you better.",
                if off < 0.0 { "too far" } else { "too short" },
                if off < 0.0 { format!("{} lower", percent(-off)) } else { format!("{} higher", percent(off)) },
            ));
        }
    });

    if !now.sessions.is_empty() {
        sessions(ui, now);
    }
}

fn sessions(ui: &mut Ui, now: &Snapshot) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        title(ui, "Past sessions", "");
        egui::Grid::new("sessions")
            .num_columns(6)
            .spacing([34.0, 8.0])
            .show(ui, |ui| {
                for name in [
                    "When",
                    "Profile",
                    "Minutes",
                    "Flicks",
                    "Clean",
                    "Typical miss",
                ] {
                    ui.label(RichText::new(name).small().color(MUTED));
                }
                ui.end_row();
                for session in now.sessions.iter().rev().take(8) {
                    ui.label(ago(session.ended));
                    ui.label(&session.profile);
                    ui.label(session.minutes.to_string());
                    ui.label(session.flicks.to_string());
                    ui.label(percent(session.clean));
                    ui.label(signed(session.miss).trim_start_matches('+'));
                    ui.end_row();
                }
            });
    });
}

fn ago(seconds: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let minutes = now.saturating_sub(seconds) / 60;
    match minutes {
        0..=1 => "just now".to_owned(),
        2..=119 => format!("{minutes} minutes ago"),
        120..=2879 => format!("{} hours ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}
