//! Panel de detalle lateral para inspeccionar comando, ruta, binario, riesgo y acciones rápidas.

use eframe::egui::{
    self, Button, CornerRadius, Margin, RichText, ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};

use super::{
    ACCENT, ACCENT_SOFT, BG, BORDER, CARD, DANGER, DANGER_BG, MUTED, PANEL, SUCCESS, SUCCESS_BG,
    TEXT, UiAction, WARNING, WARNING_BG, badge,
    icons::{self, Icon},
};
use crate::model::{
    BinaryStatus, RiskLevel, ServiceItem, ServiceStartMode, StartupItem, SystemSnapshot, TabId,
    TaskItem,
};

pub fn show_detail_panel(
    ui: &mut Ui,
    tab: TabId,
    snapshot: &SystemSnapshot,
    selected_id: Option<&str>,
) -> Option<UiAction> {
    if tab == TabId::Backups {
        return None;
    }

    let mut action = None;
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            let Some(sel) = selected_id else {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(
                            "Selecciona una entrada para inspeccionar su ruta, binario y acciones.",
                        )
                        .size(12.5)
                        .color(MUTED),
                    );
                });
                return;
            };

            ScrollArea::vertical()
                .id_salt("detail_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| match tab {
                    TabId::Startup => {
                        if let Some(item) = snapshot.startup.iter().find(|i| i.id == sel) {
                            action = show_startup_detail(ui, item);
                        } else {
                            missing_selection(ui);
                        }
                    }
                    TabId::Tasks => {
                        if let Some(task) = snapshot.tasks.iter().find(|t| t.id == sel) {
                            action = show_task_detail(ui, task);
                        } else {
                            missing_selection(ui);
                        }
                    }
                    TabId::Services => {
                        if let Some(svc) = snapshot.services.iter().find(|s| s.id == sel) {
                            action = show_service_detail(ui, svc);
                        } else {
                            missing_selection(ui);
                        }
                    }
                    TabId::Backups => {}
                });
        });

    action
}

fn missing_selection(ui: &mut Ui) {
    ui.label(
        RichText::new("La entrada seleccionada ya no se encuentra en la vista actual.")
            .color(MUTED),
    );
}

fn show_startup_detail(ui: &mut Ui, item: &StartupItem) -> Option<UiAction> {
    let mut action = None;

    ui.label(RichText::new(&item.name).size(16.0).strong().color(TEXT));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        badge(ui, item.origin.label(), ACCENT, ACCENT_SOFT);
        if item.enabled {
            badge(ui, "Habilitado", SUCCESS, SUCCESS_BG);
        } else {
            badge(ui, "Deshabilitado", MUTED, CARD);
        }
        risk_badge(ui, item.risk);
        if item.requires_admin {
            badge(ui, "Requiere admin", WARNING, WARNING_BG);
        }
    });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);

    detail_field(ui, "Origen / Clave exacta", &item.location_path);
    detail_field(ui, "Comando completo", &item.raw_command);
    binary_status_section(
        ui,
        item.executable_path.as_deref(),
        item.binary_status,
        item.company.as_deref(),
        item.description.as_deref(),
    );

    if !item.supports_toggle {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Las entradas RunOnce se ejecutan una sola vez y Windows no las controla con StartupApproved.")
                .size(11.5)
                .color(WARNING),
        );
    }

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(8.0);

    if item.supports_toggle {
        let lbl = if item.enabled {
            "Deshabilitar (reversible)"
        } else {
            "Habilitar"
        };
        let btn = Button::new(RichText::new(lbl).strong().color(BG)).fill(ACCENT);
        if ui.add_sized([ui.available_width(), 30.0], btn).clicked() {
            action = Some(UiAction::RequestToggleStartup(item.id.clone()));
        }
        ui.add_space(6.0);
    }

    if item.binary_status == BinaryStatus::Missing
        && delete_warning_button(ui, "Eliminar entrada huérfana (con respaldo)").clicked()
    {
        action = Some(UiAction::RequestDeleteStartup(item.id.clone()));
    }

    if let Some(a) = common_copy_and_open_actions(
        ui,
        &item.raw_command,
        &item.location_path,
        item.executable_path.as_deref(),
    ) {
        action = Some(a);
    }

    action
}

fn show_task_detail(ui: &mut Ui, task: &TaskItem) -> Option<UiAction> {
    let mut action = None;

    ui.label(RichText::new(&task.name).size(16.0).strong().color(TEXT));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        badge(ui, "Tarea", ACCENT, ACCENT_SOFT);
        if task.enabled {
            badge(ui, "Habilitada", SUCCESS, SUCCESS_BG);
        } else {
            badge(ui, "Deshabilitada", MUTED, CARD);
        }
        risk_badge(ui, task.risk);
        if task.requires_admin {
            badge(ui, "Requiere admin", WARNING, WARNING_BG);
        }
    });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);

    detail_field(ui, "Ruta de tarea", &task.task_path);
    if !task.triggers.is_empty() {
        detail_field(ui, "Desencadenadores (Triggers)", &task.triggers.join(", "));
    }
    if let Some(author) = &task.author {
        detail_field(ui, "Autor", author);
    }
    if let Some(desc) = &task.description {
        detail_field(ui, "Descripción de la tarea", desc);
    }
    detail_field(
        ui,
        "Comando / Acción",
        if task.raw_command.is_empty() {
            "(Sin acción ejecutable)"
        } else {
            &task.raw_command
        },
    );
    binary_status_section(
        ui,
        task.executable_path.as_deref(),
        task.binary_status,
        task.company.as_deref(),
        task.file_description.as_deref(),
    );

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(8.0);

    let lbl = if task.enabled {
        "Deshabilitar tarea (reversible)"
    } else {
        "Habilitar tarea"
    };
    let btn = Button::new(RichText::new(lbl).strong().color(BG)).fill(ACCENT);
    if ui.add_sized([ui.available_width(), 30.0], btn).clicked() {
        action = Some(UiAction::RequestToggleTask(task.id.clone()));
    }
    ui.add_space(6.0);

    if task.binary_status == BinaryStatus::Missing
        && delete_warning_button(ui, "Eliminar tarea huérfana (con respaldo)").clicked()
    {
        action = Some(UiAction::RequestDeleteTask(task.id.clone()));
    }

    if let Some(a) = common_copy_and_open_actions(
        ui,
        &task.raw_command,
        &task.task_path,
        task.executable_path.as_deref(),
    ) {
        action = Some(a);
    }

    action
}

fn show_service_detail(ui: &mut Ui, svc: &ServiceItem) -> Option<UiAction> {
    let mut action = None;

    ui.label(
        RichText::new(&svc.display_name)
            .size(16.0)
            .strong()
            .color(TEXT),
    );
    ui.label(
        RichText::new(format!("Nombre interno: {}", svc.service_name))
            .size(12.0)
            .color(MUTED),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        badge(ui, "Servicio", ACCENT, ACCENT_SOFT);
        badge(
            ui,
            svc.run_state.label(),
            if svc.run_state == crate::model::ServiceRunState::Running {
                SUCCESS
            } else {
                MUTED
            },
            if svc.run_state == crate::model::ServiceRunState::Running {
                SUCCESS_BG
            } else {
                CARD
            },
        );
        badge(ui, svc.start_mode.label(), ACCENT, ACCENT_SOFT);
        risk_badge(ui, svc.risk);
        if svc.protected {
            badge(ui, "Protegido", WARNING, WARNING_BG);
        } else {
            badge(ui, "Requiere admin", WARNING, WARNING_BG);
        }
    });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);

    if let Some(reason) = &svc.protection_reason {
        egui::Frame::new()
            .fill(WARNING_BG)
            .stroke(Stroke::new(1.0, WARNING.linear_multiply(0.45)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    icons::paint(Icon::Lock, ui.painter(), r, WARNING);
                    ui.label(
                        RichText::new(format!("Solo lectura: {reason}"))
                            .size(12.0)
                            .color(WARNING),
                    );
                });
            });
        ui.add_space(6.0);
    }

    if let Some(desc) = &svc.description {
        detail_field(ui, "Descripción del servicio", desc);
    }
    if let Some(acct) = &svc.account {
        detail_field(ui, "Cuenta de inicio", acct);
    }
    detail_field(ui, "Comando / Binario", &svc.raw_command);
    binary_status_section(
        ui,
        svc.executable_path.as_deref(),
        svc.binary_status,
        svc.company.as_deref(),
        svc.file_description.as_deref(),
    );

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(8.0);

    if !svc.protected && svc.start_mode.is_configurable() {
        ui.label(
            RichText::new("Cambiar tipo de inicio (con respaldo previo):")
                .size(12.0)
                .color(MUTED),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for target in [
                ServiceStartMode::Automatic,
                ServiceStartMode::Manual,
                ServiceStartMode::Disabled,
            ] {
                let current = svc.start_mode == target
                    || (svc.start_mode == ServiceStartMode::AutomaticDelayed
                        && target == ServiceStartMode::Automatic);
                let btn = Button::new(RichText::new(target.label()).size(12.0).color(if current {
                    BG
                } else {
                    TEXT
                }))
                .fill(if current { ACCENT } else { CARD })
                .stroke(Stroke::new(1.0, if current { ACCENT } else { BORDER }));
                if ui.add_enabled(!current, btn).clicked() {
                    action = Some(UiAction::RequestServiceMode {
                        service_id: svc.id.clone(),
                        target_mode: target,
                    });
                }
            }
        });
        ui.add_space(6.0);
    }

    if !svc.protected && svc.binary_status == BinaryStatus::Missing {
        if delete_warning_button(ui, "Eliminar servicio huérfano (con respaldo .reg)").clicked() {
            action = Some(UiAction::RequestDeleteService(svc.id.clone()));
        }
        if svc.run_state != crate::model::ServiceRunState::Stopped {
            ui.label(
                RichText::new(
                    "Aviso: el servicio sigue activo; detén o deshabilita antes de eliminar.",
                )
                .size(11.0)
                .color(WARNING),
            );
            ui.add_space(4.0);
        }
    }

    if let Some(a) = common_copy_and_open_actions(
        ui,
        &svc.raw_command,
        &svc.service_name,
        svc.executable_path.as_deref(),
    ) {
        action = Some(a);
    }

    action
}

fn detail_field(ui: &mut Ui, label: &str, value: &str) {
    ui.label(RichText::new(label).size(11.0).color(MUTED));
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(value).size(12.0).color(TEXT));
        });
    ui.add_space(5.0);
}

fn binary_status_section(
    ui: &mut Ui,
    exe_path: Option<&str>,
    status: BinaryStatus,
    company: Option<&str>,
    file_desc: Option<&str>,
) {
    ui.label(
        RichText::new("Inspección de binario")
            .size(11.0)
            .color(MUTED),
    );
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Estado:").size(12.0).color(MUTED));
                match status {
                    BinaryStatus::Found => badge(ui, "OK (archivo existe)", SUCCESS, SUCCESS_BG),
                    BinaryStatus::Missing => {
                        badge(ui, "No encontrado (ruta rota)", DANGER, DANGER_BG)
                    }
                    BinaryStatus::NotApplicable => badge(ui, "No aplica", MUTED, PANEL),
                }
            });
            if let Some(p) = exe_path {
                ui.add_space(3.0);
                ui.label(RichText::new(p).size(11.5).color(TEXT));
            }
            if let Some(c) = company {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(format!("Empresa: {c}"))
                        .size(11.5)
                        .color(ACCENT),
                );
            }
            if let Some(d) = file_desc {
                ui.label(
                    RichText::new(format!("Archivo: {d}"))
                        .size(11.5)
                        .color(MUTED),
                );
            }
        });
    ui.add_space(5.0);
}

fn risk_badge(ui: &mut Ui, risk: RiskLevel) {
    let (fg, bg) = match risk {
        RiskLevel::Low => (SUCCESS, SUCCESS_BG),
        RiskLevel::Medium => (ACCENT, ACCENT_SOFT),
        RiskLevel::High | RiskLevel::Protected => (WARNING, WARNING_BG),
    };
    badge(ui, &format!("Riesgo: {}", risk.label()), fg, bg);
}

fn common_copy_and_open_actions(
    ui: &mut Ui,
    command: &str,
    path_ref: &str,
    exe_path: Option<&str>,
) -> Option<UiAction> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if let Some(exe) = exe_path
            && icon_button(ui, Icon::FolderOpen, "Abrir ubicación").clicked()
        {
            action = Some(UiAction::OpenLocation(exe.to_owned()));
        }
        if !command.is_empty() && icon_button(ui, Icon::Copy, "Copiar comando").clicked() {
            action = Some(UiAction::CopyText {
                label: "Comando",
                value: command.to_owned(),
            });
        }
        if !path_ref.is_empty() && icon_button(ui, Icon::Copy, "Copiar ruta").clicked() {
            action = Some(UiAction::CopyText {
                label: "Ruta",
                value: path_ref.to_owned(),
            });
        }
    });
    action
}

fn icon_button(ui: &mut Ui, icon: Icon, label: &str) -> egui::Response {
    let btn = Button::new(RichText::new(format!("    {label}")).size(12.0).color(TEXT))
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER));
    let resp = ui.add(btn);
    let color = if resp.hovered() { ACCENT } else { MUTED };
    let icon_rect = egui::Rect::from_center_size(
        pos2(resp.rect.left() + 14.0, resp.rect.center().y),
        vec2(12.0, 12.0),
    );
    icons::paint(icon, ui.painter(), icon_rect, color);
    resp
}

fn delete_warning_button(ui: &mut Ui, label: &str) -> egui::Response {
    let btn = Button::new(
        RichText::new(format!("    {label}"))
            .size(12.0)
            .color(WARNING)
            .strong(),
    )
    .fill(WARNING_BG)
    .stroke(Stroke::new(1.0, WARNING.linear_multiply(0.5)));
    let resp = ui.add_sized([ui.available_width(), 28.0], btn);
    let icon_rect = egui::Rect::from_center_size(
        pos2(resp.rect.left() + 14.0, resp.rect.center().y),
        vec2(12.0, 12.0),
    );
    icons::paint(Icon::Trash, ui.painter(), icon_rect, WARNING);
    ui.add_space(6.0);
    resp
}
