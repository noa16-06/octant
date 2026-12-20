//! Mouse, DPI, and how to start and stop Octant.

use eframe::egui::{self, RichText, Ui};
use octant_core::profile::MouseId;
use octant_ipc::{Request, Response, Snapshot};

use crate::theme::{card, MUTED};
use crate::widgets::title;
use crate::Service;

#[derive(Default)]
pub struct Settings {
    mice: Option<Vec<MouseId>>,
    dpi: Option<u32>,
}

impl Settings {
    pub fn show(&mut self, ui: &mut Ui, now: &Snapshot, service: &mut Service) {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(
                ui,
                "Mouse",
                "Some keyboards also show up as a mouse. Pick the one you aim with.",
            );
            ui.horizontal(|ui| {
                let current = now.mouse.as_ref().map_or("None yet", |m| m.name.as_str());
                egui::ComboBox::from_id_salt("mouse")
                    .selected_text(current)
                    .width(340.0)
                    .show_ui(ui, |ui| {
                        if self.mice.is_none() {
                            if let Some(Response::Mice(mice)) = service.ask(Request::Mice) {
                                self.mice = Some(mice);
                            }
                        }
                        for mouse in self.mice.iter().flatten() {
                            if ui
                                .selectable_label(now.mouse.as_ref() == Some(mouse), &mouse.name)
                                .clicked()
                            {
                                service.tell(Request::SetMouse(Some(mouse.clone())));
                            }
                        }
                    });
                if ui.button("Find it by moving").clicked() {
                    service.tell(Request::SetMouse(None));
                    self.mice = None;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("DPI");
                let mut dpi = self.dpi.unwrap_or(now.dpi);
                let field = ui.add(egui::DragValue::new(&mut dpi).range(50..=50_000).speed(10));
                if field.changed() {
                    self.dpi = Some(dpi);
                }
                if (field.lost_focus() || field.drag_stopped()) && self.dpi.is_some() {
                    service.tell(Request::SetDpi(dpi));
                    self.dpi = None;
                }
                ui.label(
                    RichText::new(
                        "as set on your mouse; Octant needs it to tell flicks from slow movement",
                    )
                    .small()
                    .color(MUTED),
                );
            });
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(ui, "Only while a game runs", "Steam: paste this into the launch options of the game. Lutris: use the part before %command% as command prefix.");
            command(ui, "octantd play -- %command%");
            ui.add_space(8.0);
            title(ui, "Switch on and off in a game", "Bind this command to a key in your desktop's shortcut settings.");
            command(ui, "octantd toggle");
            ui.label(RichText::new("Or hold the left, right and middle mouse buttons together for a second.").small().color(MUTED));
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(ui, "Anti-cheat", "");
            ui.label(
                "Octant never touches the game, but games see a virtual mouse instead of your real one. \
                 Few games say whether they allow that. Check the rules first, and do not use Octant where they forbid it.",
            );
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    title(
                        ui,
                        "Stop Octant",
                        "Hands your mouse back. Profiles and settings stay.",
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Stop").clicked() {
                        service.tell(Request::Quit);
                    }
                });
            });
            ui.label(
                RichText::new(format!(
                    "{} reports per second  ·  added delay {} µs, 99% below {} µs",
                    now.reports_per_s, now.delay_us.typical, now.delay_us.p99
                ))
                .small()
                .color(MUTED),
            );
        });
    }
}

fn command(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.code(text);
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
    });
}
