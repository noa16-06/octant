//! Profiles, and the gain of each direction.

use eframe::egui::{self, RichText, Ui};
use octant_core::direction::MAX_DEVIATION;
use octant_core::profile::DEFAULT_PROFILE;
use octant_core::{Gains, NAMES};
use octant_ipc::{Request, Response, Snapshot};

use crate::theme::{card, MUTED};
use crate::widgets::{primary, signed, title};
use crate::Service;

#[derive(Default)]
pub struct Profiles {
    names: Option<Vec<String>>,
    new_name: String,
    deleting: Option<String>,
    /// Slider positions that are not saved yet.
    draft: Option<Gains>,
}

impl Profiles {
    pub fn show(&mut self, ui: &mut Ui, now: &Snapshot, service: &mut Service) {
        if self.names.is_none() {
            if let Some(Response::Profiles(names)) = service.ask(Request::Profiles) {
                self.names = Some(names);
            }
        }
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(
                ui,
                "Profiles",
                "One per game is a good start, because sensitivity and zoom differ.",
            );
            for name in self.names.clone().unwrap_or_default() {
                ui.horizontal(|ui| {
                    if ui.radio(name == now.profile, &name).clicked() && name != now.profile {
                        service.tell(Request::SelectProfile(name.clone()));
                        self.draft = None;
                    }
                    if name != DEFAULT_PROFILE {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Delete").clicked() {
                                self.deleting = Some(name.clone());
                            }
                        });
                    }
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_name)
                        .hint_text("New profile name")
                        .desired_width(220.0),
                );
                let name = self.new_name.trim().to_owned();
                if ui
                    .add_enabled(!name.is_empty(), egui::Button::new("Create"))
                    .clicked()
                    && service.tell(Request::CreateProfile(name))
                {
                    self.new_name.clear();
                    self.names = None;
                    self.draft = None;
                }
            });
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(
                ui,
                &format!("Sensitivity per direction in {}", now.profile),
                "Compared with your normal sensitivity. The average always stays the same.",
            );
            let mut gains = self.draft.unwrap_or(now.calibrated);
            ui.add_space(4.0);
            egui::Grid::new("gains")
                .num_columns(3)
                .spacing([26.0, 8.0])
                .show(ui, |ui| {
                    for text in ["Direction", "Calibrated", "In use now"] {
                        ui.label(RichText::new(text).small().color(MUTED));
                    }
                    ui.end_row();
                    for (i, name) in NAMES.iter().enumerate() {
                        ui.label(*name);
                        // The slider rounds what it is given and calls that a change,
                        // so it gets a rounded value to begin with.
                        let mut change = ((gains[i] - 1.0) * 1000.0).round() / 10.0;
                        let limit = MAX_DEVIATION * 100.0;
                        let slider = egui::Slider::new(&mut change, -limit..=limit)
                            .suffix("%")
                            .fixed_decimals(1)
                            .trailing_fill(false);
                        if ui.add(slider).changed() {
                            gains[i] = 1.0 + change / 100.0;
                            self.draft = Some(gains);
                        }
                        ui.label(signed(now.current[i] - 1.0));
                        ui.end_row();
                    }
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if let Some(draft) = self.draft {
                    if primary(ui, "Save changes").clicked()
                        && service.tell(Request::SetGains(draft))
                    {
                        self.draft = None;
                    }
                    if ui.button("Discard").clicked() {
                        self.draft = None;
                    }
                } else if now.current != now.calibrated && ui.button("Undo fine-tuning").clicked() {
                    service.tell(Request::ResetFineTuning);
                }
            });
        });
        self.confirm_delete(ui, service);
    }

    fn confirm_delete(&mut self, ui: &mut Ui, service: &mut Service) {
        let Some(name) = self.deleting.clone() else {
            return;
        };
        let dialog = egui::Modal::new(egui::Id::unique("delete")).show(ui.ctx(), |ui| {
            title(
                ui,
                &format!("Delete the profile {name}?"),
                "Its calibration is lost for good.",
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
                    service.tell(Request::DeleteProfile(name.clone()));
                    self.names = None;
                    self.draft = None;
                    ui.close();
                }
                if ui.button("Keep it").clicked() {
                    ui.close();
                }
            });
        });
        if dialog.should_close() {
            self.deleting = None;
        }
    }
}
