//! Barra superior, barra de filtros y listas compactas virtualizadas por pestaña.

use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, Id, Label, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, vec2,
};

use super::{
    ACCENT, ACCENT_SOFT, BG, BORDER, CARD, DANGER, DANGER_BG, MUTED, PANEL, SUCCESS, SUCCESS_BG,
    TEXT, UiAction, WARNING, WARNING_BG, badge,
    icons::{self, Icon},
};
use crate::{
    backup::BackupRecord,
    export::ExportFormat,
    model::{
        BinaryStatus, FilterChip, ServiceItem, ServiceRunState, ServiceStartMode, StartupItem,
        SystemSnapshot, TabId, TaskItem,
    },
};

const ROW_HEIGHT: f32 = 46.0;

pub struct FilterState {
    pub search_query: String,
    pub chip: FilterChip,
    pub hide_microsoft_startup: bool,
    pub hide_microsoft_tasks: bool,
    pub hide_microsoft_services: bool,
    pub focus_search_once: bool,
}

impl Default for FilterState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            chip: FilterChip::All,
            hide_microsoft_startup: false,
            hide_microsoft_tasks: true,
            hide_microsoft_services: true,
            focus_search_once: false,
        }
    }
}

impl FilterState {
    pub fn hide_microsoft_for_mut(&mut self, tab: TabId) -> Option<&mut bool> {
        match tab {
            TabId::Startup => Some(&mut self.hide_microsoft_startup),
            TabId::Tasks => Some(&mut self.hide_microsoft_tasks),
            TabId::Services => Some(&mut self.hide_microsoft_services),
            TabId::Backups => None,
        }
    }

    pub fn hide_microsoft_for(&self, tab: TabId) -> bool {
        match tab {
            TabId::Startup => self.hide_microsoft_startup,
            TabId::Tasks => self.hide_microsoft_tasks,
            TabId::Services => self.hide_microsoft_services,
            TabId::Backups => false,
        }
    }
}

pub fn show_top_bar(
    ui: &mut Ui,
    active_tab: TabId,
    snapshot: &SystemSnapshot,
    backup_count: usize,
    elevated: bool,
    busy: bool,
) -> Option<UiAction> {
    let mut action = None;

    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Identidad CleanBoot
                let (icon_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                icons::paint(Icon::ShieldBolt, ui.painter(), icon_rect, ACCENT);
                ui.label(RichText::new("CleanBoot").size(16.0).strong().color(TEXT));
                ui.label(
                    RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .size(11.0)
                        .color(MUTED),
                );

                ui.separator();

                // Pestañas principales
                for tab in TabId::ALL {
                    let count = match tab {
                        TabId::Startup => snapshot.startup.len(),
                        TabId::Tasks => snapshot.tasks.len(),
                        TabId::Services => snapshot.services.len(),
                        TabId::Backups => backup_count,
                    };
                    let selected = tab == active_tab;
                    let text = format!("{} ({count})", tab.label());
                    let btn = Button::new(RichText::new(text).strong().color(if selected {
                        BG
                    } else {
                        TEXT
                    }))
                    .fill(if selected { ACCENT } else { CARD })
                    .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }));

                    if ui.add(btn).clicked() {
                        action = Some(UiAction::SelectTab(tab));
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !elevated {
                        let admin_btn = Button::new(
                            RichText::new("    Reiniciar como admin")
                                .color(WARNING)
                                .strong(),
                        )
                        .fill(WARNING_BG)
                        .stroke(Stroke::new(1.0, WARNING.linear_multiply(0.5)));
                        let resp = ui
                            .add(admin_btn)
                            .on_hover_text("Relanzar CleanBoot con elevación UAC");
                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(resp.rect.left() + 14.0, resp.rect.center().y),
                            vec2(13.0, 13.0),
                        );
                        icons::paint(Icon::Admin, ui.painter(), icon_rect, WARNING);
                        if resp.clicked() {
                            action = Some(UiAction::RelaunchAdmin);
                        }
                    }

                    if elevated {
                        badge(ui, "Administrador", SUCCESS, SUCCESS_BG);
                    } else {
                        badge(ui, "Usuario normal", WARNING, WARNING_BG);
                    }

                    ui.separator();

                    let exp_resp = ui.menu_button("    Exportar", |ui| {
                        if ui.button("Exportar informe JSON (.json)").clicked() {
                            action = Some(UiAction::Export(ExportFormat::Json));
                            ui.close();
                        }
                        if ui.button("Exportar informe Markdown (.md)").clicked() {
                            action = Some(UiAction::Export(ExportFormat::Markdown));
                            ui.close();
                        }
                    });
                    let exp_icon_rect = egui::Rect::from_center_size(
                        egui::pos2(
                            exp_resp.response.rect.left() + 14.0,
                            exp_resp.response.rect.center().y,
                        ),
                        vec2(13.0, 13.0),
                    );
                    icons::paint(Icon::Export, ui.painter(), exp_icon_rect, ACCENT);

                    let sug_btn =
                        Button::new(RichText::new("    Sugerencias").color(ACCENT).strong())
                            .fill(ACCENT_SOFT)
                            .stroke(Stroke::new(1.0, ACCENT.linear_multiply(0.5)));
                    let sug_resp = ui
                        .add(sug_btn)
                        .on_hover_text("Revisar elementos huérfanos y sugerencias curadas");
                    let sug_icon_rect = egui::Rect::from_center_size(
                        egui::pos2(sug_resp.rect.left() + 14.0, sug_resp.rect.center().y),
                        vec2(13.0, 13.0),
                    );
                    icons::paint(Icon::Sparkles, ui.painter(), sug_icon_rect, ACCENT);
                    if sug_resp.clicked() {
                        action = Some(UiAction::OpenSuggestions);
                    }

                    let refresh_label = if busy {
                        "    Cargando..."
                    } else {
                        "    Actualizar"
                    };
                    let refresh_btn = ui
                        .add_enabled(!busy, Button::new(refresh_label))
                        .on_hover_text("Volver a inspeccionar el sistema (F5)");
                    let ref_icon_rect = egui::Rect::from_center_size(
                        egui::pos2(refresh_btn.rect.left() + 14.0, refresh_btn.rect.center().y),
                        vec2(13.0, 13.0),
                    );
                    icons::paint(
                        Icon::Refresh,
                        ui.painter(),
                        ref_icon_rect,
                        if busy { MUTED } else { ACCENT },
                    );
                    if refresh_btn.clicked() {
                        action = Some(UiAction::Refresh);
                    }
                });
            });
        });

    action
}

pub fn show_filter_bar(ui: &mut Ui, tab: TabId, filters: &mut FilterState) {
    if tab == TabId::Backups {
        return;
    }

    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (s_rect, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                icons::paint(Icon::Search, ui.painter(), s_rect, MUTED);

                let search_id = Id::unique("cleanboot_search_box");
                let edit = TextEdit::singleline(&mut filters.search_query)
                    .id(search_id)
                    .hint_text("Buscar por nombre, empresa, comando o ruta (Ctrl+F)")
                    .desired_width(270.0);
                let resp = ui.add(edit);
                if filters.focus_search_once {
                    resp.request_focus();
                    filters.focus_search_once = false;
                }
                if !filters.search_query.is_empty()
                    && ui
                        .add(Button::new("×").small())
                        .on_hover_text("Limpiar búsqueda (Esc)")
                        .clicked()
                {
                    filters.search_query.clear();
                }

                ui.separator();

                for chip in FilterChip::ALL {
                    let selected = filters.chip == chip;
                    let btn =
                        Button::new(RichText::new(chip.label()).size(12.0).color(if selected {
                            BG
                        } else {
                            TEXT
                        }))
                        .fill(if selected { ACCENT } else { CARD })
                        .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }));
                    if ui.add(btn).clicked() {
                        filters.chip = chip;
                    }
                }

                if let Some(hide_flag) = filters.hide_microsoft_for_mut(tab) {
                    ui.separator();
                    ui.checkbox(hide_flag, "Ocultar Microsoft/sistema");
                }
            });
        });
}

pub fn show_tab_list(
    ui: &mut Ui,
    tab: TabId,
    snapshot: &SystemSnapshot,
    backups: &[BackupRecord],
    backups_dir: &str,
    filters: &FilterState,
    selected_id: Option<&str>,
) -> Option<UiAction> {
    let query_lower = filters.search_query.trim().to_lowercase();
    let hide_ms = filters.hide_microsoft_for(tab);

    match tab {
        TabId::Startup => {
            let visible: Vec<&StartupItem> = snapshot
                .startup
                .iter()
                .filter(|item| {
                    item.filter_view()
                        .matches(&query_lower, filters.chip, hide_ms)
                })
                .collect();
            show_startup_list(ui, &visible, snapshot.startup.len(), selected_id)
        }
        TabId::Tasks => {
            let visible: Vec<&TaskItem> = snapshot
                .tasks
                .iter()
                .filter(|task| {
                    task.filter_view()
                        .matches(&query_lower, filters.chip, hide_ms)
                })
                .collect();
            show_tasks_list(ui, &visible, snapshot.tasks.len(), selected_id)
        }
        TabId::Services => {
            let visible: Vec<&ServiceItem> = snapshot
                .services
                .iter()
                .filter(|svc| {
                    svc.filter_view()
                        .matches(&query_lower, filters.chip, hide_ms)
                })
                .collect();
            show_services_list(ui, &visible, snapshot.services.len(), selected_id)
        }
        TabId::Backups => show_backups_list(ui, backups, backups_dir),
    }
}

fn show_list_header(ui: &mut Ui, shown: usize, total: usize, subtitle: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("Mostrando {shown} de {total} elementos"))
                .size(12.0)
                .color(MUTED),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(subtitle).size(11.5).color(MUTED));
        });
    });
    ui.add_space(4.0);
}

fn show_startup_list(
    ui: &mut Ui,
    items: &[&StartupItem],
    total: usize,
    selected_id: Option<&str>,
) -> Option<UiAction> {
    let mut action = None;
    show_list_header(
        ui,
        items.len(),
        total,
        "Control reversible mediante StartupApproved",
    );

    if items.is_empty() {
        empty_state(
            ui,
            "No hay elementos de inicio que coincidan con el filtro.",
        );
        return None;
    }

    ScrollArea::vertical()
        .id_salt("startup_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, items.len(), |ui, range| {
            for item in &items[range] {
                let is_selected = selected_id == Some(item.id.as_str());
                if let Some(a) = paint_entry_row(
                    ui,
                    is_selected,
                    &item.name,
                    &item.location_path,
                    item.origin.label(),
                    item.requires_admin,
                    false,
                    item.company.as_deref(),
                    item.binary_status,
                    item.enabled,
                    if item.enabled {
                        ("Activo", SUCCESS, SUCCESS_BG)
                    } else {
                        ("Deshabilitado", MUTED, CARD)
                    },
                    if !item.supports_toggle {
                        RowButton::ReadOnly("RunOnce")
                    } else if item.enabled {
                        RowButton::Toggle("Deshabilitar", false)
                    } else {
                        RowButton::Toggle("Habilitar", true)
                    },
                ) {
                    match a {
                        RowClick::Select => {
                            action = Some(UiAction::SelectItem(Some(item.id.clone())))
                        }
                        RowClick::Toggle => {
                            action = Some(UiAction::RequestToggleStartup(item.id.clone()))
                        }
                    }
                }
            }
        });
    action
}

fn show_tasks_list(
    ui: &mut Ui,
    tasks: &[&TaskItem],
    total: usize,
    selected_id: Option<&str>,
) -> Option<UiAction> {
    let mut action = None;
    show_list_header(
        ui,
        tasks.len(),
        total,
        "Fuente XML independiente del idioma del sistema",
    );

    if tasks.is_empty() {
        empty_state(ui, "No hay tareas programadas que coincidan con el filtro.");
        return None;
    }

    ScrollArea::vertical()
        .id_salt("tasks_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, tasks.len(), |ui, range| {
            for task in &tasks[range] {
                let is_selected = selected_id == Some(task.id.as_str());
                let trigger_str = if task.triggers.is_empty() {
                    task.task_path.clone()
                } else {
                    format!("{} · {}", task.triggers.join(", "), task.task_path)
                };
                if let Some(a) = paint_entry_row(
                    ui,
                    is_selected,
                    &task.name,
                    &trigger_str,
                    "Tarea",
                    task.requires_admin,
                    false,
                    task.company.as_deref().or(task.author.as_deref()),
                    task.binary_status,
                    task.enabled,
                    if task.enabled {
                        ("Habilitada", SUCCESS, SUCCESS_BG)
                    } else {
                        ("Deshabilitada", MUTED, CARD)
                    },
                    if task.enabled {
                        RowButton::Toggle("Deshabilitar", false)
                    } else {
                        RowButton::Toggle("Habilitar", true)
                    },
                ) {
                    match a {
                        RowClick::Select => {
                            action = Some(UiAction::SelectItem(Some(task.id.clone())))
                        }
                        RowClick::Toggle => {
                            action = Some(UiAction::RequestToggleTask(task.id.clone()))
                        }
                    }
                }
            }
        });
    action
}

fn show_services_list(
    ui: &mut Ui,
    services: &[&ServiceItem],
    total: usize,
    selected_id: Option<&str>,
) -> Option<UiAction> {
    let mut action = None;
    show_list_header(
        ui,
        services.len(),
        total,
        "Enumeración Win32 SCM · servicios esenciales protegidos",
    );

    if services.is_empty() {
        empty_state(ui, "No hay servicios que coincidan con el filtro.");
        return None;
    }

    ScrollArea::vertical()
        .id_salt("services_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, services.len(), |ui, range| {
            for svc in &services[range] {
                let is_selected = selected_id == Some(svc.id.as_str());
                let sub = format!("{} · {}", svc.service_name, svc.run_state.label());
                let state_badge = match (svc.start_mode, svc.run_state) {
                    (ServiceStartMode::Disabled, _) => ("Deshabilitado", MUTED, CARD),
                    (_, ServiceRunState::Running) => (svc.start_mode.label(), SUCCESS, SUCCESS_BG),
                    _ => (svc.start_mode.label(), ACCENT, ACCENT_SOFT),
                };

                let row_btn = if svc.protected || !svc.start_mode.is_configurable() {
                    RowButton::ReadOnly("Protegido")
                } else if svc.start_mode == ServiceStartMode::Disabled {
                    RowButton::Toggle("Poner Manual", true)
                } else {
                    RowButton::Toggle("Deshabilitar", false)
                };

                if let Some(a) = paint_entry_row(
                    ui,
                    is_selected,
                    &svc.display_name,
                    &sub,
                    "Servicio",
                    svc.requires_admin && !svc.protected,
                    svc.protected,
                    svc.company.as_deref(),
                    svc.binary_status,
                    svc.start_mode != ServiceStartMode::Disabled,
                    state_badge,
                    row_btn,
                ) {
                    match a {
                        RowClick::Select => {
                            action = Some(UiAction::SelectItem(Some(svc.id.clone())))
                        }
                        RowClick::Toggle => {
                            let target_mode = if svc.start_mode == ServiceStartMode::Disabled {
                                ServiceStartMode::Manual
                            } else {
                                ServiceStartMode::Disabled
                            };
                            action = Some(UiAction::RequestServiceMode {
                                service_id: svc.id.clone(),
                                target_mode,
                            });
                        }
                    }
                }
            }
        });
    action
}

fn show_backups_list(ui: &mut Ui, backups: &[BackupRecord], backups_dir: &str) -> Option<UiAction> {
    let mut action = None;

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} respaldos guardados en:", backups.len()))
                .size(12.0)
                .color(MUTED),
        );
        ui.add(Label::new(RichText::new(backups_dir).size(12.0).color(ACCENT)).truncate());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Abrir carpeta").clicked() {
                action = Some(UiAction::OpenBackupsFolder);
            }
        });
    });
    ui.add_space(6.0);

    if backups.is_empty() {
        empty_state(
            ui,
            "Todavía no hay respaldos. Cada modificación crea automáticamente un snapshot JSON previo.",
        );
        return action;
    }

    ScrollArea::vertical()
        .id_salt("backups_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 58.0, backups.len(), |ui, range| {
            for rec in &backups[range] {
                let s = &rec.snapshot;
                egui::Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    badge(ui, s.category.label(), ACCENT, ACCENT_SOFT);
                                    ui.label(RichText::new(&s.item_name).strong().color(TEXT));
                                    ui.label(
                                        RichText::new(&s.created_at_local).size(11.5).color(MUTED),
                                    );
                                    if let Some(restored) = &s.restored_at {
                                        badge(
                                            ui,
                                            &format!("Restaurado ({restored})"),
                                            SUCCESS,
                                            SUCCESS_BG,
                                        );
                                    }
                                });
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        s.change_summary, s.target_id
                                    ))
                                    .size(11.5)
                                    .color(MUTED),
                                );
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let btn =
                                    Button::new(RichText::new("Restaurar").color(BG).strong())
                                        .fill(ACCENT);
                                if ui.add(btn).clicked() {
                                    action =
                                        Some(UiAction::RequestRestoreBackup(rec.file_path.clone()));
                                }
                            });
                        });
                    });
                ui.add_space(4.0);
            }
        });

    action
}

enum RowButton<'a> {
    Toggle(&'a str, bool),
    ReadOnly(&'a str),
}

enum RowClick {
    Select,
    Toggle,
}

#[allow(clippy::too_many_arguments)]
fn paint_entry_row(
    ui: &mut Ui,
    selected: bool,
    name: &str,
    subline: &str,
    origin_label: &str,
    requires_admin: bool,
    protected: bool,
    company: Option<&str>,
    binary_status: BinaryStatus,
    _enabled: bool,
    state_badge: (&str, Color32, Color32),
    row_button: RowButton<'_>,
) -> Option<RowClick> {
    let mut result = None;

    let fill = if selected { ACCENT_SOFT } else { CARD };
    let stroke_color = if selected { ACCENT } else { BORDER };

    let frame_resp = egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke_color))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_min_height(ROW_HEIGHT - 12.0);
            ui.horizontal(|ui| {
                // Botón derecho primero para reservar su ancho fijo
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    match row_button {
                        RowButton::Toggle(lbl, positive) => {
                            let btn = Button::new(
                                RichText::new(lbl)
                                    .size(11.5)
                                    .color(if positive { BG } else { TEXT })
                                    .strong(),
                            )
                            .fill(if positive { ACCENT } else { PANEL })
                            .stroke(Stroke::new(1.0, if positive { ACCENT } else { BORDER }));
                            if ui.add_sized([92.0, 24.0], btn).clicked() {
                                result = Some(RowClick::Toggle);
                            }
                        }
                        RowButton::ReadOnly(lbl) => {
                            badge(ui, lbl, WARNING, WARNING_BG);
                        }
                    }

                    badge(ui, state_badge.0, state_badge.1, state_badge.2);

                    if binary_status == BinaryStatus::Missing {
                        badge(ui, "No encontrado", DANGER, DANGER_BG);
                    } else if let Some(comp) = company {
                        ui.allocate_ui_with_layout(
                            vec2(155.0, 20.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add(
                                    Label::new(RichText::new(comp).size(11.5).color(MUTED))
                                        .truncate(),
                                )
                                .on_hover_text(comp);
                            },
                        );
                    }

                    if protected {
                        badge(ui, "Protegido", WARNING, WARNING_BG);
                    } else if requires_admin {
                        badge(ui, "Requiere admin", WARNING, WARNING_BG);
                    }

                    badge(ui, origin_label, ACCENT, ACCENT_SOFT);

                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(
                                Label::new(RichText::new(name).strong().size(13.0).color(TEXT))
                                    .truncate(),
                            );
                            ui.add(
                                Label::new(RichText::new(subline).size(11.0).color(MUTED))
                                    .truncate(),
                            );
                        });
                    });
                });
            });
        });

    let click_resp = frame_resp.response.interact(Sense::click());
    if click_resp.clicked() && result.is_none() {
        result = Some(RowClick::Select);
    }
    ui.add_space(3.0);
    result
}

fn empty_state(ui: &mut Ui, message: &str) {
    ui.centered_and_justified(|ui| {
        ui.label(RichText::new(message).size(13.0).color(MUTED));
    });
}
