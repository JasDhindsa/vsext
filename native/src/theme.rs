use eframe::egui::{self, Color32, Rect, Stroke};

pub const PANEL: Color32 = Color32::from_gray(32);
pub const POPUP: Color32 = Color32::from_gray(39);
pub const HOVER: Color32 = Color32::from_gray(47);
pub const SELECTED: Color32 = Color32::from_gray(57);
pub const BORDER: Color32 = Color32::from_gray(72);
pub const DIVIDER: Color32 = Color32::from_gray(55);
pub const TEXT: Color32 = Color32::from_gray(240);
pub const MUTED: Color32 = Color32::from_gray(176);
pub const ACCENT: Color32 = Color32::from_rgb(140, 172, 210);
pub const WARNING: Color32 = Color32::from_rgb(228, 187, 145);

pub fn visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.window_fill = POPUP;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.extreme_bg_color = PANEL;
    visuals.selection.bg_fill = SELECTED;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.text_cursor.stroke.color = ACCENT;
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke.color = BORDER;
    visuals.widgets.inactive.bg_fill = HOVER;
    visuals.widgets.hovered.bg_fill = SELECTED;
    visuals.widgets.active.bg_fill = SELECTED;
    visuals.widgets.hovered.bg_stroke.color = BORDER;
    visuals.widgets.active.bg_stroke.color = ACCENT;
    visuals.popup_shadow = egui::epaint::Shadow::NONE;
    visuals
}

pub fn selection_mark(painter: &egui::Painter, row: Rect) {
    let center = row.left_center() + egui::vec2(3.0, 0.0);
    painter.rect_filled(
        Rect::from_center_size(center, egui::vec2(2.0, 14.0)),
        1,
        ACCENT,
    );
}
