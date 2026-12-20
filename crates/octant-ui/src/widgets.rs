//! The charts and controls Octant draws itself.

use std::f32::consts::TAU;

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, RichText, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2,
};
use octant_core::flick::CLEAN;
use octant_core::stats::Summary;
use octant_core::{DIRECTIONS, NAMES};

use crate::theme::{BACKGROUND, CARD, LINE, MUTED, RAISED, TEXT, WITH};

pub fn percent(value: f64) -> String {
    format!("{:.0}%", value * 100.0)
}

/// With a sign and one decimal; a rounded zero gets no sign.
pub fn signed(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 10.0;
    if rounded == 0.0 {
        "0.0%".to_owned()
    } else {
        format!("{rounded:+.1}%")
    }
}

pub fn title(ui: &mut Ui, text: &str, detail: &str) {
    ui.label(RichText::new(text).size(16.0).strong());
    if !detail.is_empty() {
        ui.label(RichText::new(detail).small().color(MUTED));
    }
}

/// One headline number with its name and a short explanation.
pub fn tile(ui: &mut Ui, name: &str, value: &str, detail: &str) {
    crate::theme::card().inner_margin(14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(name).small().color(MUTED));
        ui.label(RichText::new(value).size(27.0).strong());
        ui.label(RichText::new(detail).small().color(MUTED));
    });
}

pub fn primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).strong().color(Color32::WHITE))
            .fill(WITH.gamma_multiply(0.85)),
    )
}

pub fn switch(ui: &mut Ui, on: bool, name: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(46.0, 26.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    if response.clicked() {
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(response.id, on);
    let fill = RAISED.lerp_to_gamma(WITH, t);
    ui.painter().rect_filled(rect, CornerRadius::same(13), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(13),
            Stroke::new(1.5, TEXT),
            StrokeKind::Outside,
        );
    }
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, t);
    ui.painter()
        .circle_filled(pos2(x, rect.center().y), 9.5, Color32::WHITE);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One line in the direction chart.
pub struct Series<'a> {
    pub name: &'a str,
    pub color: Color32,
    pub summary: &'a Summary,
}

/// Furthest over- or undershoot the direction chart can show.
const SCALE: f64 = 0.25;

/// Shows where flicks land: on the bright ring is exact, further out is too
/// far, further in is too short.
pub fn directions(ui: &mut Ui, size: f32, series: &[Series]) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter_at(rect);
    let centre = rect.center();
    let ring = size * 0.205;
    let distance = |error: f64| ring * (1.0 + (error.clamp(-SCALE, SCALE) / SCALE * 0.72) as f32);
    let place = |i: usize, r: f32| {
        let angle = i as f32 / DIRECTIONS as f32 * TAU;
        centre + vec2(angle.cos(), -angle.sin()) * r
    };

    painter.circle_filled(centre, distance(SCALE), BACKGROUND);
    for (i, _) in NAMES.iter().enumerate() {
        painter.line_segment([centre, place(i, distance(SCALE))], Stroke::new(1.0, LINE));
    }
    for error in [-0.2, -0.1, 0.1, 0.2] {
        painter.circle_stroke(centre, distance(error), Stroke::new(1.0, LINE));
    }
    painter.circle_stroke(centre, ring, Stroke::new(1.5, MUTED));

    for line in series {
        let points: Vec<Option<Pos2>> = line
            .summary
            .by_direction
            .iter()
            .enumerate()
            .map(|(i, error)| error.map(|e| place(i, distance(e))))
            .collect();
        // Only neighbours are joined, so missing directions stay visible.
        for i in 0..DIRECTIONS {
            if let (Some(a), Some(b)) = (points[i], points[(i + 1) % DIRECTIONS]) {
                painter.line_segment([a, b], Stroke::new(2.0, line.color));
            }
        }
        for point in points.into_iter().flatten() {
            painter.circle(point, 4.5, line.color, Stroke::new(2.0, BACKGROUND));
        }
    }

    for (i, name) in NAMES.iter().enumerate() {
        let anchor = place(i, size * 0.435);
        let values: Vec<_> = series.iter().map(|s| s.summary.by_direction[i]).collect();
        painter.text(
            anchor - vec2(0.0, 8.0),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(12.5),
            MUTED,
        );
        let value = values
            .first()
            .copied()
            .flatten()
            .map_or("no data".to_owned(), signed);
        painter.text(
            anchor + vec2(0.0, 8.0),
            Align2::CENTER_CENTER,
            value,
            FontId::proportional(13.5),
            TEXT,
        );
    }

    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let offset = pointer - centre;
    let hovered = octant_core::direction::nearest(octant_core::direction::angle(
        offset.x.into(),
        offset.y.into(),
    ));
    painter.line_segment(
        [centre, place(hovered, distance(SCALE))],
        Stroke::new(1.5, TEXT),
    );
    response.on_hover_ui_at_pointer(|ui| {
        ui.strong(NAMES[hovered]);
        for line in series {
            ui.horizontal(|ui| {
                dot(ui, line.color);
                let flicks = line.summary.flicks_by_direction[hovered];
                ui.label(match line.summary.by_direction[hovered] {
                    Some(error) => format!("{}: {} from {flicks} flicks", line.name, signed(error)),
                    None => format!("{}: no flicks yet", line.name),
                });
            });
        }
    });
}

fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, color);
}

pub fn legend(ui: &mut Ui, series: &[Series]) {
    ui.horizontal_wrapped(|ui| {
        for line in series {
            dot(ui, line.color);
            ui.label(RichText::new(line.name).small().color(MUTED));
            ui.add_space(8.0);
        }
    });
}

/// Shares of short, clean and long flicks in one bar, each with its number.
pub fn balance(ui: &mut Ui, summary: &Summary) {
    let parts = [
        ("Too short", summary.under, WITH.gamma_multiply(0.45)),
        ("Clean", summary.clean, WITH),
        ("Too far", summary.over, WITH.gamma_multiply(0.45)),
    ];
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
    if summary.flicks == 0 {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), RAISED);
    } else {
        let mut left = rect.left();
        for (_, share, color) in parts {
            let part = width * share as f32;
            if part > 2.0 {
                let bar =
                    Rect::from_min_size(pos2(left, rect.top()), vec2(part - 2.0, rect.height()));
                ui.painter().rect_filled(bar, CornerRadius::same(4), color);
            }
            left += part;
        }
    }
    ui.columns(3, |columns| {
        let aligns = [egui::Align::Min, egui::Align::Center, egui::Align::Max];
        for ((ui, (name, share, _)), align) in columns.iter_mut().zip(parts).zip(aligns) {
            ui.with_layout(egui::Layout::top_down(align), |ui| {
                ui.label(
                    RichText::new(format!("{name}  {}", percent(share)))
                        .small()
                        .color(MUTED),
                );
            });
        }
    });
}

/// The latest flicks one by one: bars above the line went too far, bars below
/// fell short. The shaded band counts as clean.
pub fn flicks(ui: &mut Ui, height: f32, errors: &[f64]) {
    const SLOTS: usize = 60;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect);
    let plot = rect.with_min_x(rect.left() + 64.0);
    let half = plot.height() / 2.0 - 4.0;
    let y = |error: f64| plot.center().y - (error.clamp(-SCALE, SCALE) / SCALE) as f32 * half;

    let band = Rect::from_min_max(pos2(plot.left(), y(CLEAN)), pos2(plot.right(), y(-CLEAN)));
    painter.rect_filled(band, CornerRadius::ZERO, RAISED);
    painter.hline(plot.x_range(), plot.center().y, Stroke::new(1.0, MUTED));
    for (error, name) in [(0.18, "too far"), (0.0, "exact"), (-0.18, "too short")] {
        painter.text(
            pos2(rect.left(), y(error)),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(12.0),
            MUTED,
        );
    }
    if errors.is_empty() {
        painter.text(
            plot.center() - vec2(0.0, half * 0.6),
            Align2::CENTER_CENTER,
            "Your flicks appear here while you play",
            FontId::proportional(13.0),
            MUTED,
        );
        return;
    }

    let step = plot.width() / SLOTS as f32;
    let shown = &errors[errors.len().saturating_sub(SLOTS)..];
    let hovered = response
        .hover_pos()
        .map(|p| ((p.x - plot.left()) / step).floor());
    for (i, error) in shown.iter().enumerate() {
        let x = plot.left() + step * (i as f32 + 0.5);
        let bar = Rect::from_two_pos(
            pos2(x - step * 0.32, plot.center().y),
            pos2(x + step * 0.32, y(*error)),
        );
        let color = if hovered == Some(i as f32) {
            TEXT
        } else {
            WITH
        };
        painter.rect_filled(bar, CornerRadius::same(2), color);
    }
    if let Some(error) = hovered
        .filter(|h| *h >= 0.0)
        .and_then(|h| shown.get(h as usize))
    {
        response.on_hover_text_at_pointer(format!("{} {}", signed(*error), verdict(*error)));
    }
}

fn verdict(error: f64) -> &'static str {
    if error > CLEAN {
        "(too far)"
    } else if error < -CLEAN {
        "(too short)"
    } else {
        "(clean)"
    }
}

/// The Octant mark: eight spokes around a point.
pub fn mark(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    for i in 0..DIRECTIONS {
        let angle = i as f32 / DIRECTIONS as f32 * TAU;
        let direction = vec2(angle.cos(), angle.sin());
        let color = if i % 2 == 0 {
            WITH
        } else {
            WITH.gamma_multiply(0.5)
        };
        ui.painter().add(Shape::line_segment(
            [
                rect.center() + direction * size * 0.2,
                rect.center() + direction * size * 0.46,
            ],
            Stroke::new(size * 0.09, color),
        ));
    }
    ui.painter()
        .circle(rect.center(), size * 0.09, TEXT, Stroke::new(1.0, CARD));
}
