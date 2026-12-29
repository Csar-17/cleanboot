//! Diálogos modales oscuros de confirmación, eliminación segura, sugerencias y avisos UAC.

use std::path::PathBuf;

use eframe::egui::{
    self, Align2, Button, Color32, CornerRadius, Margin, RichText, ScrollArea, Sense, Stroke, Ui,
    vec2,
};

use super::{
    ACCENT, ACCENT_SOFT, BG, BORDER, CARD, DANGER, DANGER_BG, MUTED, PANEL, SUCCESS, SUCCESS_BG,
    TEXT, UiAction, WARNING, WARNING_BG, badge,
    icons::{self, Icon},
};
use crate::{
    model::ServiceStartMode,
    suggestions::{CatalogRisk, SuggestionCandidate, SuggestionsReport},
};

#[derive(Clone, Debug)]
pub enum ModalState {
    ConfirmToggleStartup {
        item_id: String,
        name: String,
        location: String,
        target_enabled: bool,
        requires_admin: bool,
    },
    ConfirmDeleteStartup {
        item_id: String,
        name: String,
        location: String,
        backup_note: String,
        requires_admin: bool,
    },
    ConfirmToggleTask {
        task_id: String,
        name: String,
        task_path: String,
        target_enabled: bool,
        requires_admin: bool,
    },
    ConfirmDeleteTask {
        task_id: String,
        name: String,
        task_path: String,
        backup_note: String,
        requires_admin: bool,
    },
    ConfirmServiceMode {
        service_id: String,
        service_name: String,
        display_name: String,
        current_mode: ServiceStartMode,
        target_mode: ServiceStartMode,
    },
    ConfirmDeleteService {
        service_id: String,
        service_name: String,
        display_name: String,
        registry_key: String,
        backup_note: String,
    },
    ConfirmRestore {
        file_path: PathBuf,
        item_name: String,
        category_label: String,
        previous_desc: String,
        requires_admin: bool,
    },
    Suggestions(SuggestionsReport),
    ConfirmSuggestionsBatch {
        selected: Vec<SuggestionCandidate>,
        requires_admin: bool,
    },
    AccessDenied {
        message: String,
    },
}

pub fn show_modal(ctx: &egui::Context, modal: &mut ModalState, elevated: bool) -> Option<UiAction> {
    let mut backdrop_action = None;
    let mut win_action = None;

    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("cleanboot_modal_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(155));
            if resp.clicked() {
                backdrop_action = Some(UiAction::CancelModal);
            }
        });

    let modal_width = match modal {
        ModalState::Suggestions(_) => (screen.width() - 48.0).clamp(500.0, 840.0),
        ModalState::ConfirmSuggestionsBatch { .. } => (screen.width() - 48.0).clamp(460.0, 580.0),
        _ => 470.0,
    };
    let modal_max_height = (screen.height() - 36.0).max(360.0);
    let suggestions_scroll_height = (screen.height() * 0.56).clamp(260.0, 520.0);

    egui::Window::new("cleanboot_modal_window")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .default_width(modal_width)
        .min_width(modal_width)
        .max_size(vec2(modal_width, modal_max_height))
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
                backup_reassurance(ui, "Se guardará un snapshot JSON con el estado previo antes de aplicar el cambio.");
                if *requires_admin && !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(ui, verb, *requires_admin && !elevated, false);
            }
            ModalState::ConfirmDeleteStartup {
                name,
                location,
                backup_note,
                requires_admin,
                ..
            } => {
                modal_header(
                    ui,
                    Icon::Trash,
                    "Eliminar elemento huérfano de inicio",
                    WARNING,
                );
                modal_body_box(
                    ui,
                    &[
                        ("Elemento (ruta no encontrada)", name),
                        ("Ubicación exacta a retirar", location),
                        ("Respaldo previo", backup_note),
                    ],
                );
                if *requires_admin && !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(
                    ui,
                    "Eliminar con respaldo",
                    *requires_admin && !elevated,
                    true,
                );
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
                backup_reassurance(ui, "Se guardará un snapshot JSON con el estado previo antes de aplicar el cambio.");
                if *requires_admin && !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(ui, verb, *requires_admin && !elevated, false);
            }
            ModalState::ConfirmDeleteTask {
                name,
                task_path,
                backup_note,
                requires_admin,
                ..
            } => {
                modal_header(ui, Icon::Trash, "Eliminar tarea programada huérfana", WARNING);
                modal_body_box(
                    ui,
                    &[
                        ("Tarea", name),
                        ("Ruta de tarea a eliminar", task_path),
                        ("Respaldo XML previo", backup_note),
                    ],
                );
                if *requires_admin && !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(
                    ui,
                    "Eliminar con respaldo",
                    *requires_admin && !elevated,
                    true,
                );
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
                backup_reassurance(ui, "Se guardará un snapshot JSON con el estado previo antes de aplicar el cambio.");
                if !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(ui, "Aplicar cambio", !elevated, false);
            }
            ModalState::ConfirmDeleteService {
                service_name,
                display_name,
                registry_key,
                backup_note,
                ..
            } => {
                modal_header(ui, Icon::Trash, "Eliminar servicio huérfano", WARNING);
                modal_body_box(
                    ui,
                    &[
                        ("Servicio", display_name),
                        ("Nombre interno", service_name),
                        ("Clave que se exportará antes de borrar", registry_key),
                        ("Destino del respaldo", backup_note),
                    ],
                );
                if !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(ui, "Eliminar con respaldo", !elevated, true);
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
                win_action = modal_confirm_buttons(
                    ui,
                    "Restaurar ahora",
                    *requires_admin && !elevated,
                    false,
                );
            }
            ModalState::Suggestions(report) => {
                win_action =
                    show_suggestions_modal(ui, report, elevated, suggestions_scroll_height);
            }
            ModalState::ConfirmSuggestionsBatch {
                selected,
                requires_admin,
            } => {
                modal_header(
                    ui,
                    Icon::Sparkles,
                    "Confirmar sugerencias seleccionadas",
                    ACCENT,
                );
                ui.label(
                    RichText::new(format!(
                        "Se aplicarán {} cambios, guardando un respaldo individual previo para cada elemento:",
                        selected.len()
                    ))
                    .size(12.5)
                    .color(TEXT),
                );
                ui.add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("confirm_suggestions_scroll")
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for cand in selected.iter() {
                            egui::Frame::new()
                                .fill(CARD)
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        badge(ui, cand.op.action_label(), ACCENT, ACCENT_SOFT);
                                        ui.label(RichText::new(&cand.title).strong().color(TEXT));
                                    });
                                    ui.label(
                                        RichText::new(&cand.subtitle).size(11.5).color(MUTED),
                                    );
                                });
                            ui.add_space(4.0);
                        }
                    });
                ui.add_space(6.0);
                if *requires_admin && !elevated {
                    admin_warning(ui);
                }
                win_action = modal_confirm_buttons(
                    ui,
                    "Confirmar y aplicar (con respaldo)",
                    *requires_admin && !elevated,
                    false,
                );
            }
            ModalState::AccessDenied { message } => {
                modal_header(ui, Icon::Warning, "Permisos insuficientes", WARNING);
                ui.add_space(6.0);
                ui.label(RichText::new(message.as_str()).size(12.5).color(TEXT));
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

fn show_suggestions_modal(
    ui: &mut Ui,
    report: &mut SuggestionsReport,
    elevated: bool,
    scroll_height: f32,
) -> Option<UiAction> {
    let mut action = None;

    modal_header(
        ui,
        Icon::Sparkles,
        "Asistente de Sugerencias (revisión transparente)",
        ACCENT,
    );
    ui.label(
        RichText::new(
            "Ningún cambio se aplica automáticamente. Revisa cada grupo, marca solo lo que desees modificar y confirma.",
        )
        .size(12.0)
        .color(MUTED),
    );
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!(
                    "Servicios ya en Manual y Detenido: {} (no requieren cambios).",
                    report.manual_stopped_count
                ))
                .size(12.0)
                .color(SUCCESS),
            );
        });
    ui.add_space(8.0);

    ScrollArea::vertical()
        .id_salt("suggestions_scroll")
        .min_scrolled_height(scroll_height)
        .max_height(scroll_height)
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Grupo A — Huérfanos con ruta rota ({})",
                        report.group_a_orphans.len()
                    ))
                    .size(13.0)
                    .strong()
                    .color(WARNING),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !report.group_a_orphans.is_empty() {
                        let all_checked = report.group_a_orphans.iter().all(|c| c.checked);
                        let toggle_lbl = if all_checked {
                            "Desmarcar Grupo A"
                        } else {
                            "Marcar Grupo A"
                        };
                        if ui.button(toggle_lbl).clicked() {
                            for c in &mut report.group_a_orphans {
                                c.checked = !all_checked;
                            }
                        }
                    }
                });
            });
            ui.add_space(4.0);

            if report.group_a_orphans.is_empty() {
                ui.label(
                    RichText::new("No se detectaron entradas huérfanas con ruta rota.")
                        .size(12.0)
                        .color(MUTED),
                );
            } else {
                for cand in &mut report.group_a_orphans {
                    suggestion_row(ui, cand);
                }
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            ui.label(
                RichText::new(format!(
                    "Grupo B — En Automático / En ejecución o actualizadores curados ({})",
                    report.group_b_curated.len()
                ))
                .size(13.0)
                .strong()
                .color(ACCENT),
            );
            ui.label(
                RichText::new("Todos desmarcados por defecto para evitar cambios inesperados.")
                    .size(11.5)
                    .color(MUTED),
            );
            ui.add_space(4.0);

            if report.group_b_curated.is_empty() {
                ui.label(
                    RichText::new(
                        "No hay candidatos recomendados en Automático o actualizadores activos.",
                    )
                    .size(12.0)
                    .color(MUTED),
                );
            } else {
                for cand in &mut report.group_b_curated {
                    suggestion_row(ui, cand);
                }
            }
        });

    ui.add_space(8.0);
    let checked_count = report.total_checked();
    let needs_admin = report.any_checked_requires_admin() && !elevated;
    if needs_admin {
        admin_warning(ui);
    }

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{checked_count} seleccionados"))
                .size(12.0)
                .color(if checked_count > 0 { ACCENT } else { MUTED }),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let apply_btn = if checked_count > 0 {
                Button::new(
                    RichText::new("Aplicar seleccionados (con respaldo)")
                        .strong()
                        .color(BG),
                )
                .fill(ACCENT)
                .stroke(Stroke::new(1.0, ACCENT))
            } else {
                Button::new(
                    RichText::new("Aplicar seleccionados (con respaldo)")
                        .strong()
                        .color(Color32::from_rgb(205, 218, 230)),
                )
                .fill(Color32::from_rgb(38, 48, 60))
                .stroke(Stroke::new(1.0, Color32::from_rgb(78, 96, 114)))
            };
            if ui.add_enabled(checked_count > 0, apply_btn).clicked() {
                action = Some(UiAction::ApplySuggestions(report.checked_ops()));
            }
            if needs_admin {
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
            if ui.button("Cerrar").clicked() {
                action = Some(UiAction::CancelModal);
            }
        });
    });

    action
}

fn suggestion_row(ui: &mut Ui, cand: &mut SuggestionCandidate) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, if cand.checked { ACCENT } else { BORDER }))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.checkbox(&mut cand.checked, "");
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&cand.title).strong().color(TEXT));
                        badge(ui, &cand.category_label, ACCENT, ACCENT_SOFT);
                        badge(ui, &cand.current_state, MUTED, PANEL);
                        badge(ui, cand.op.action_label(), ACCENT, ACCENT_SOFT);
                        match cand.risk {
                            CatalogRisk::Seguro => badge(ui, "Seguro", SUCCESS, SUCCESS_BG),
                            CatalogRisk::Depende => badge(ui, "Depende", WARNING, WARNING_BG),
                            CatalogRisk::Critico => badge(ui, "Crítico", DANGER, DANGER_BG),
                        }
                        if cand.requires_admin {
                            badge(ui, "Requiere admin", WARNING, WARNING_BG);
                        }
                    });
                    ui.label(RichText::new(&cand.subtitle).size(11.5).color(MUTED));
                    ui.label(RichText::new(&cand.description).size(12.0).color(TEXT));
                    ui.label(
                        RichText::new(format!("Efecto: {}", cand.side_effect_note))
                            .size(11.5)
                            .color(WARNING),
                    );
                });
            });
        });
    ui.add_space(4.0);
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

fn backup_reassurance(ui: &mut Ui, msg: &str) {
    ui.label(RichText::new(msg).size(11.5).color(ACCENT));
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
                RichText::new("Este cambio afecta al sistema y normalmente requiere permisos de Administrador.")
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
    warning_style: bool,
) -> Option<UiAction> {
    let mut action = None;
    ui.add_space(4.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let confirm = Button::new(RichText::new(confirm_label).strong().color(BG))
            .fill(if warning_style { WARNING } else { ACCENT });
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
