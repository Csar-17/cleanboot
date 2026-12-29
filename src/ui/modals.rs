//! Diálogos modales oscuros de confirmación y avisos de permisos antes de modificar o restaurar.

use std::path::PathBuf;

use eframe::egui::{
    self, Align2, Button, Color32, CornerRadius, Margin, RichText, Sense, Stroke, Ui, vec2,
};

use super::{
    ACCENT, BG, BORDER, CARD, MUTED, PANEL, TEXT, UiAction, WARNING, WARNING_BG,
    icons::{self, Icon},
};
use crate::model::ServiceStartMode;

#[derive(Clone, Debug)]
pub enum ModalState {
    ConfirmToggleStartup {
        item_id: String,
        name: String,
        location: String,
        target_enabled: bool,
        requires_admin: bool,
    },
    ConfirmToggleTask {
        task_id: String,
        name: String,
        task_path: String,
        target_enabled: bool,
        requires_admin: bool,
    },
    ConfirmServiceMode {
        service_id: String,
        service_name: String,
        display_name: String,
        current_mode: ServiceStartMode,
        target_mode: ServiceStartMode,
    },
    ConfirmRestore {
        file_path: PathBuf,
        item_name: String,
        category_label: String,
        previous_desc: String,
        requires_admin: bool,
    },
    AccessDenied {
        message: String,
    },
}

pub fn show_modal(ctx: &egui::Context, modal: &ModalState, elevated: bool) -> Option<UiAction> {
    let mut backdrop_action = None;
    let mut win_action = None;

    // Fondo atenuado bloqueante
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("cleanboot_modal_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
            if resp.clicked() {
                backdrop_action = Some(UiAction::CancelModal);
            }
        });

    egui::Window::new("cleanboot_modal_window")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size(vec2(460.0, 0.0))
        .order(egui::Order::Foreground)
        .frame(
            egui::Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.5, ACCENT.linear_multiply(0.7)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16)),
        )
        .show(ctx, |ui| match modal {
            ModalState::ConfirmToggleStartup {
                name,
                location,
                target_enabled,
                requires_admin,
                ..
            } => {
                let verb = if *target_enabled {
                    "Habilitar"
                } else {
                    "Deshabilitar"
                };
                modal_header(
                    ui,
                    Icon::ShieldBolt,
                    &format!("{verb} elemento de inicio"),
                    ACCENT,
                );
                modal_body_box(
                    ui,
                    &[
                        ("Elemento", name),
                        ("Ubicación", location),
                        (
                            "Cambio",
                            if *target_enabled {
                                "Deshabilitado -> Habilitado (StartupApproved)"
                            } else {
                                "Habilitado -> Deshabilitado (StartupApproved)"
                            },
                        ),
                    ],
                );
                backup_reassurance(ui);
                if *requires_admin && !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(ui, verb, *requires_admin && !elevated);
            }
            ModalState::ConfirmToggleTask {
                name,
                task_path,
                target_enabled,
                requires_admin,
                ..
            } => {
                let verb = if *target_enabled {
                    "Habilitar"
                } else {
                    "Deshabilitar"
                };
                modal_header(
                    ui,
                    Icon::ShieldBolt,
                    &format!("{verb} tarea programada"),
                    ACCENT,
                );
                modal_body_box(
                    ui,
                    &[
                        ("Tarea", name),
                        ("Ruta", task_path),
                        (
                            "Cambio",
                            if *target_enabled {
                                "Deshabilitada -> Habilitada"
                            } else {
                                "Habilitada -> Deshabilitada"
                            },
                        ),
                    ],
                );
                backup_reassurance(ui);
                if *requires_admin && !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(ui, verb, *requires_admin && !elevated);
            }
            ModalState::ConfirmServiceMode {
                service_name,
                display_name,
                current_mode,
                target_mode,
                ..
            } => {
                modal_header(ui, Icon::ShieldBolt, "Cambiar inicio del servicio", ACCENT);
                let transition = format!("{} -> {}", current_mode.label(), target_mode.label());
                modal_body_box(
                    ui,
                    &[
                        ("Servicio", display_name),
                        ("Nombre interno", service_name),
                        ("Cambio", &transition),
                    ],
                );
                backup_reassurance(ui);
                if !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(ui, "Aplicar cambio", !elevated);
            }
            ModalState::ConfirmRestore {
                item_name,
                category_label,
                previous_desc,
                requires_admin,
                ..
            } => {
                modal_header(ui, Icon::Restore, "Restaurar respaldo previo", ACCENT);
                modal_body_box(
                    ui,
                    &[
                        ("Categoría", category_label),
                        ("Elemento", item_name),
                        ("Estado a restaurar", previous_desc),
                    ],
                );
                if *requires_admin && !elevated {
                    admin_warning(ui);
                }
                win_action =
                    modal_confirm_buttons(ui, "Restaurar ahora", *requires_admin && !elevated);
            }
            ModalState::AccessDenied { message } => {
                modal_header(ui, Icon::Warning, "Permisos insuficientes", WARNING);
                ui.add_space(6.0);
                ui.label(RichText::new(message).size(12.5).color(TEXT));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !elevated {
                            let admin_btn = Button::new(
                                RichText::new("Reiniciar como admin").color(BG).strong(),
                            )
                            .fill(WARNING);
                            if ui.add(admin_btn).clicked() {
                                win_action = Some(UiAction::RelaunchAdmin);
                            }
                        }
                        if ui.button("Cerrar").clicked() {
                            win_action = Some(UiAction::CancelModal);
                        }
                    });
                });
            }
        });

    win_action.or(backdrop_action)
}

fn modal_header(ui: &mut Ui, icon: Icon, title: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        icons::paint(icon, ui.painter(), r, color);
        ui.label(RichText::new(title).size(15.5).strong().color(TEXT));
    });
    ui.add_space(6.0);
}

fn modal_body_box(ui: &mut Ui, rows: &[(&str, &str)]) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (k, v) in rows {
                ui.label(RichText::new(*k).size(11.0).color(MUTED));
                ui.label(RichText::new(*v).size(12.5).color(TEXT));
                ui.add_space(4.0);
            }
        });
    ui.add_space(8.0);
}

fn backup_reassurance(ui: &mut Ui) {
    ui.label(
        RichText::new("Se guardará automáticamente un snapshot JSON con el estado previo antes de aplicar el cambio.")
            .size(11.5)
            .color(ACCENT),
    );
    ui.add_space(6.0);
}

fn admin_warning(ui: &mut Ui) {
    egui::Frame::new()
        .fill(WARNING_BG)
        .stroke(Stroke::new(1.0, WARNING.linear_multiply(0.5)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Este elemento pertenece al sistema y normalmente requiere permisos de Administrador.")
                    .size(12.0)
                    .color(WARNING),
            );
        });
    ui.add_space(6.0);
}

fn modal_confirm_buttons(
    ui: &mut Ui,
    confirm_label: &str,
    offer_admin_relaunch: bool,
) -> Option<UiAction> {
    let mut action = None;
    ui.add_space(4.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let confirm = Button::new(RichText::new(confirm_label).strong().color(BG)).fill(ACCENT);
        if ui.add(confirm).clicked() {
            action = Some(UiAction::ConfirmModal);
        }
        if offer_admin_relaunch {
            let admin = Button::new(
                RichText::new("Reiniciar como admin")
                    .color(WARNING)
                    .strong(),
            )
            .fill(WARNING_BG)
            .stroke(Stroke::new(1.0, WARNING.linear_multiply(0.5)));
            if ui.add(admin).clicked() {
                action = Some(UiAction::RelaunchAdmin);
            }
        }
        if ui.button("Cancelar").clicked() {
            action = Some(UiAction::CancelModal);
        }
    });
    action
}
