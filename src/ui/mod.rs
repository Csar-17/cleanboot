//! Tema oscuro con acento verde agua y componentes compartidos de interfaz.

pub mod details;
pub mod icons;
pub mod modals;
pub mod tabs;

use std::path::PathBuf;

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Ui, vec2};

use crate::{
    export::ExportFormat,
    model::{ServiceStartMode, TabId},
    suggestions::SuggestionCandidate,
};

pub const BG: Color32 = Color32::from_rgb(14, 19, 25);
pub const PANEL: Color32 = Color32::from_rgb(22, 29, 37);
pub const CARD: Color32 = Color32::from_rgb(28, 36, 46);
pub const BORDER: Color32 = Color32::from_rgb(42, 54, 65);
pub const ACCENT: Color32 = Color32::from_rgb(76, 230, 195);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(23, 62, 63);
pub const TEXT: Color32 = Color32::from_rgb(218, 228, 238);
pub const MUTED: Color32 = Color32::from_rgb(142, 163, 181);
pub const SUCCESS: Color32 = Color32::from_rgb(86, 220, 164);
pub const SUCCESS_BG: Color32 = Color32::from_rgb(21, 56, 44);
pub const WARNING: Color32 = Color32::from_rgb(245, 185, 92);
pub const WARNING_BG: Color32 = Color32::from_rgb(59, 44, 22);
pub const DANGER: Color32 = Color32::from_rgb(242, 118, 112);
pub const DANGER_BG: Color32 = Color32::from_rgb(63, 28, 30);

pub fn apply_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.faint_bg_color = PANEL;
    visuals.extreme_bg_color = BG;
    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke.color = TEXT;
    visuals.widgets.inactive.weak_bg_fill = CARD;
    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke.color = TEXT;
    visuals.widgets.hovered.weak_bg_fill = ACCENT_SOFT;
    visuals.widgets.hovered.bg_fill = ACCENT_SOFT;
    visuals.widgets.hovered.fg_stroke.color = ACCENT;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.weak_bg_fill = ACCENT_SOFT;
    visuals.widgets.active.fg_stroke.color = ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.text_cursor.blink = false;
    ctx.set_visuals(visuals);

    ctx.global_style_mut(|s| {
        s.interaction.selectable_labels = false;
        s.spacing.interact_size.y = 26.0;
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.item_spacing = vec2(7.0, 6.0);
        s.animation_time = 0.08;
    });
}

pub fn badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.linear_multiply(0.35)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(label).size(11.0).color(fg).strong())
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
        });
}

#[derive(Clone, Debug)]
pub enum UiAction {
    SelectTab(TabId),
    Refresh,
    RelaunchAdmin,
    OpenSuggestions,
    Export(ExportFormat),
    SelectItem(Option<String>),
    RequestToggleStartup(String),
    RequestDeleteStartup(String),
    RequestToggleTask(String),
    RequestDeleteTask(String),
    RequestServiceMode {
        service_id: String,
        target_mode: ServiceStartMode,
    },
    RequestDeleteService(String),
    RequestRestoreBackup(PathBuf),
    ApplySuggestions(Vec<SuggestionCandidate>),
    ConfirmModal,
    CancelModal,
    CopyText {
        label: &'static str,
        value: String,
    },
    OpenLocation(String),
    OpenBackupsFolder,
}
