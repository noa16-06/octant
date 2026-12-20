//! Colours and spacing. The two series colours were checked for contrast and
//! for colour-blind readers against [`CARD`].

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};

pub const BACKGROUND: Color32 = Color32::from_rgb(0x0d, 0x0f, 0x13);
pub const CARD: Color32 = Color32::from_rgb(0x14, 0x17, 0x1d);
pub const RAISED: Color32 = Color32::from_rgb(0x20, 0x25, 0x2e);
pub const LINE: Color32 = Color32::from_rgb(0x2a, 0x30, 0x3b);
pub const TEXT: Color32 = Color32::from_rgb(0xef, 0xf1, 0xf5);
pub const MUTED: Color32 = Color32::from_rgb(0x9a, 0xa3, 0xb2);

/// The player with Octant.
pub const WITH: Color32 = Color32::from_rgb(0x39, 0x87, 0xe5);
/// The player without Octant.
pub const WITHOUT: Color32 = Color32::from_rgb(0xd9, 0x59, 0x26);
pub const GOOD: Color32 = Color32::from_rgb(0x0a, 0xac, 0x23);
pub const WARNING: Color32 = Color32::from_rgb(0xfb, 0xb3, 0x15);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, 22.0, FontFamily::Proportional),
            (TextStyle::Body, 14.5, FontFamily::Proportional),
            (TextStyle::Button, 14.5, FontFamily::Proportional),
            (TextStyle::Small, 12.5, FontFamily::Proportional),
            (TextStyle::Monospace, 13.5, FontFamily::Monospace),
        ]
        .map(|(name, size, family)| (name, FontId::new(size, family)))
        .into();
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.slider_width = 190.0;

        let visuals = &mut style.visuals;
        visuals.panel_fill = BACKGROUND;
        visuals.window_fill = CARD;
        visuals.window_stroke = Stroke::new(1.0, LINE);
        visuals.extreme_bg_color = BACKGROUND;
        visuals.override_text_color = Some(TEXT);
        visuals.selection.bg_fill = WITH.gamma_multiply(0.55);
        visuals.selection.stroke = Stroke::new(1.0, TEXT);
        visuals.slider_trailing_fill = true;
        let widgets = &mut visuals.widgets;
        for widget in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            widget.corner_radius = CornerRadius::same(7);
            widget.bg_stroke = Stroke::new(1.0, LINE);
            widget.expansion = 0.0;
        }
        for (widget, fill) in [
            (&mut widgets.inactive, RAISED),
            (&mut widgets.hovered, LINE),
            (&mut widgets.active, LINE),
            (&mut widgets.open, LINE),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
        }
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    });
}

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(18))
}
