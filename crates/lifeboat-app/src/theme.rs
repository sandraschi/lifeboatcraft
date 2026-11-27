#![forbid(unsafe_code)]
//! Skins and desktop ergonomics: high-contrast themes, vector Sun/Moon toggle,
//! Ctrl+wheel zoom, cushion intensity. Reference: djcraft skins.rs / theme.rs.

use crate::state::Skin;
use egui::{Color32, Visuals};

pub const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36);

pub fn harsh_visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.panel_fill = Color32::from_rgb(10, 13, 18);
    v.window_fill = Color32::from_rgb(16, 26, 46);
    v.extreme_bg_color = Color32::from_rgb(10, 13, 18);
    v.code_bg_color = Color32::from_rgb(16, 26, 46);
    v.override_text_color = Some(Color32::from_rgb(245, 247, 250));
    v.weak_text_color = Some(Color32::from_rgb(186, 194, 206));
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(38, 54, 84));
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(48, 66, 102));
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.5, ACCENT);
    v
}

pub fn crisp_light_visuals() -> Visuals {
    let mut v = Visuals::light();
    v.panel_fill = Color32::from_rgb(248, 250, 252);
    v.window_fill = Color32::from_rgb(255, 255, 255);
    v.extreme_bg_color = Color32::from_rgb(248, 250, 252);
    v.override_text_color = Some(Color32::from_rgb(15, 23, 42));
    v.weak_text_color = Some(Color32::from_rgb(30, 41, 59));
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(203, 213, 225));
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(148, 163, 184));
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.5, ACCENT);
    v
}

pub fn rescue_amber_visuals() -> Visuals {
    let mut v = harsh_visuals();
    v.panel_fill = Color32::from_rgb(18, 12, 4);
    v.window_fill = Color32::from_rgb(30, 20, 6);
    v.override_text_color = Some(Color32::from_rgb(255, 243, 220));
    v.weak_text_color = Some(Color32::from_rgb(230, 200, 150));
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.5, AMBER);
    v.selection.bg_fill = Color32::from_rgb(120, 70, 10);
    v
}

pub fn baroque_gold_visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.panel_fill = Color32::from_rgb(44, 12, 24);
    v.window_fill = Color32::from_rgb(24, 6, 14);
    v.extreme_bg_color = Color32::from_rgb(24, 6, 14);
    v.override_text_color = Some(Color32::from_rgb(255, 246, 224));
    v.weak_text_color = Some(Color32::from_rgb(236, 204, 134));
    let gold = Color32::from_rgb(229, 184, 75);
    v.window_stroke = egui::Stroke::new(2.0, gold);
    v.widgets.noninteractive.bg_fill = Color32::from_rgb(56, 16, 30);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.5, gold);
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.2, gold);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(2.0, Color32::from_rgb(245, 197, 66));
    v.selection.bg_fill = Color32::from_rgb(138, 98, 42);
    v
}

pub fn robot_circuit_visuals() -> Visuals {
    let mut v = harsh_visuals();
    v.panel_fill = Color32::from_rgb(15, 20, 28);
    v.window_fill = Color32::from_rgb(9, 12, 18);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.2, Color32::from_rgb(56, 189, 248));
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.8, Color32::from_rgb(52, 211, 153));
    v
}

pub fn apply_skin(ctx: &egui::Context, skin: Skin) {
    match skin {
        Skin::Dark => ctx.set_visuals(harsh_visuals()),
        Skin::Light => ctx.set_visuals(crisp_light_visuals()),
        Skin::RescueAmber => ctx.set_visuals(rescue_amber_visuals()),
        Skin::BaroqueGold => ctx.set_visuals(baroque_gold_visuals()),
        Skin::RobotCircuit => ctx.set_visuals(robot_circuit_visuals()),
    }
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |style| {
            style
                .text_styles
                .insert(egui::TextStyle::Heading, egui::FontId::proportional(20.0));
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(14.5));
            style
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
            style
                .text_styles
                .insert(egui::TextStyle::Monospace, egui::FontId::monospace(13.5));
            style
                .text_styles
                .insert(egui::TextStyle::Small, egui::FontId::proportional(12.5));
        });
    }
}

/// Vector Sun / Moon toggle button (no emoji glyphs, no tofu boxes).
pub fn theme_toggle_button(ui: &mut egui::Ui, dark: bool) -> bool {
    let size = egui::vec2(28.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&resp);
        ui.painter().rect(
            rect,
            egui::CornerRadius::same(6),
            visuals.bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let center = rect.center();
        let painter = ui.painter();
        if dark {
            let sun = Color32::from_rgb(251, 191, 36);
            painter.circle_filled(center, 4.5, sun);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::TAU / 8.0;
                let dir = egui::vec2(a.cos(), a.sin());
                painter.line_segment(
                    [center + dir * 6.5, center + dir * 9.2],
                    egui::Stroke::new(1.6, sun),
                );
            }
        } else {
            let moon = Color32::from_rgb(51, 65, 85);
            painter.circle_filled(center, 6.5, moon);
            painter.circle_filled(center + egui::vec2(3.0, -2.2), 5.5, visuals.bg_fill);
        }
    }
    resp.on_hover_text("Toggle Light / Dark theme").clicked()
}

/// Ctrl+wheel / Ctrl+Plus/Minus/0 zoom. Returns the new factor when changed.
pub fn handle_zoom(ctx: &egui::Context, current: f32) -> Option<f32> {
    let scroll_y = ctx.input(|i| {
        if i.modifiers.ctrl || i.modifiers.command {
            i.smooth_scroll_delta.y
        } else {
            0.0
        }
    });
    if scroll_y.abs() > 0.0 {
        let step = if scroll_y > 0.0 {
            1.1_f32
        } else {
            1.0 / 1.1_f32
        };
        Some((current * step).clamp(0.6, 2.5))
    } else {
        None
    }
}

pub fn card_frame(ui: &mut egui::Ui, accent: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(ui.visuals().window_fill)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            let r = ui.available_rect_before_wrap();
            ui.painter().rect_filled(
                egui::Rect::from_min_size(r.min, egui::vec2(3.0, r.height().min(64.0))),
                1.0,
                accent,
            );
            add(ui);
        });
}
