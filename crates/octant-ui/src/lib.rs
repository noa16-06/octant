//! The Octant app. It only shows and asks; all the work happens in `octantd`.

pub mod link;
mod pages;
pub mod theme;
mod widgets;

use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Layout, Margin, RichText, Ui};
use octant_ipc::{Request, Response, Snapshot};

use link::Link;
use pages::{calibrate::Calibrate, profiles::Profiles, settings::Settings};
use theme::{BACKGROUND, CARD, GOOD, MUTED, WARNING};

const REFRESH: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Live,
    Calibrate,
    Profiles,
    Settings,
}

pub struct App {
    service: Service,
    pub page: Page,
    calibrate: Calibrate,
    profiles: Profiles,
    settings: Settings,
}

/// The service as the pages see it: its latest state, and a way to ask.
pub struct Service {
    link: Box<dyn Link>,
    pub now: Option<Snapshot>,
    refreshed: Option<Instant>,
    starting: Option<Instant>,
    /// The last refusal, shown until something else succeeds.
    pub error: Option<String>,
}

impl Service {
    /// Sends a request and returns whether it was accepted.
    pub fn tell(&mut self, request: Request) -> bool {
        match self.link.ask(request) {
            Ok(_) => {
                self.error = None;
                self.refreshed = None;
                true
            }
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                false
            }
        }
    }

    pub fn ask(&mut self, request: Request) -> Option<Response> {
        self.link.ask(request).ok()
    }

    fn refresh(&mut self) {
        if self.refreshed.is_some_and(|at| at.elapsed() < REFRESH) {
            return;
        }
        self.refreshed = Some(Instant::now());
        self.now = match self.link.ask(Request::Snapshot) {
            Ok(Response::Snapshot(snapshot)) => Some(*snapshot),
            _ => None,
        };
        if self.now.is_some() {
            self.starting = None;
        }
    }
}

impl App {
    pub fn new(link: Box<dyn Link>) -> Self {
        Self {
            service: Service {
                link,
                now: None,
                refreshed: None,
                starting: None,
                error: None,
            },
            page: Page::Live,
            calibrate: Calibrate::default(),
            profiles: Profiles::default(),
            settings: Settings::default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.service.refresh();
        ui.ctx().request_repaint_after(REFRESH);

        if self.calibrate.is_training() {
            self.calibrate.training(ui, &mut self.service);
            return;
        }
        egui::Panel::left("pages")
            .exact_size(190.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(CARD).inner_margin(Margin::same(16)))
            .show(ui, |ui| self.navigation(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(Margin::same(22)),
            )
            .show(ui, |ui| {
                let Some(now) = self.service.now.clone() else {
                    self.not_running(ui);
                    return;
                };
                self.header(ui, &now);
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| match self.page {
                        Page::Live => {
                            pages::live::show(ui, &now, &mut self.service, &mut self.page)
                        }
                        Page::Calibrate => self.calibrate.show(ui, &now, &mut self.service),
                        Page::Profiles => self.profiles.show(ui, &now, &mut self.service),
                        Page::Settings => self.settings.show(ui, &now, &mut self.service),
                    });
            });
    }

    /// Current target of a running training, so tests can play it.
    #[doc(hidden)]
    pub fn target(&self) -> Option<octant_core::Vec2> {
        self.calibrate.target()
    }

    fn navigation(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            widgets::mark(ui, 30.0);
            ui.label(RichText::new("Octant").size(21.0).strong());
        });
        ui.add_space(18.0);
        for (page, name) in [
            (Page::Live, "Live"),
            (Page::Calibrate, "Calibrate"),
            (Page::Profiles, "Profiles"),
            (Page::Settings, "Settings"),
        ] {
            let button =
                egui::Button::selectable(self.page == page, RichText::new(name).size(15.0));
            if ui.add_sized([ui.available_width(), 36.0], button).clicked() {
                self.page = page;
                self.service.error = None;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.label(
                RichText::new(concat!("Version ", env!("CARGO_PKG_VERSION")))
                    .small()
                    .color(MUTED),
            );
        });
    }

    fn header(&mut self, ui: &mut Ui, now: &Snapshot) {
        ui.horizontal(|ui| {
            let (color, state) = match (&now.mouse, now.enabled) {
                (None, _) => (WARNING, "Waiting for a mouse"),
                (_, true) => (GOOD, "On"),
                (_, false) => (MUTED, "Off"),
            };
            let (dot, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 5.0, color);
            ui.label(RichText::new(state).strong());
            let detail = match (&now.mouse, &now.problem) {
                (Some(mouse), _) => format!("{}  ·  profile {}", mouse.name, now.profile),
                (None, Some(problem)) => problem.clone(),
                (None, None) => String::new(),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::switch(ui, now.enabled, "Octant on").changed() {
                    self.service.tell(Request::SetEnabled(!now.enabled));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(detail).color(MUTED)).truncate());
                });
            });
        });
        if let Some(error) = &self.service.error {
            ui.label(RichText::new(format!("That did not work: {error}")).color(WARNING));
        }
    }

    fn not_running(&mut self, ui: &mut Ui) {
        let waiting = self
            .service
            .starting
            .is_some_and(|at| at.elapsed() < Duration::from_secs(4));
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.28);
            widgets::mark(ui, 88.0);
            ui.add_space(14.0);
            ui.heading("Octant is not running");
            ui.label(
                RichText::new(
                    "It works in the background and keeps going when you close this window.",
                )
                .color(MUTED),
            );
            ui.add_space(12.0);
            if waiting {
                ui.spinner();
            } else if widgets::primary(ui, "Start Octant").clicked() {
                match self.service.link.start() {
                    Ok(()) => {
                        self.service.starting = Some(Instant::now());
                        self.service.error = None;
                    }
                    Err(error) => self.service.error = Some(format!("{error:#}")),
                }
            }
            if !waiting && self.service.starting.is_some() {
                self.service.error =
                    Some("octantd did not start. Run it in a terminal to see why.".to_owned());
            }
            if let Some(error) = &self.service.error {
                ui.label(RichText::new(error).color(WARNING));
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}
