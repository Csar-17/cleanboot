//! Estado principal de CleanBoot: coordinación entre hilo secundario, respaldos e interfaz.

use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align, Color32, Context, Key, Layout, Margin, Modifiers, RichText, Stroke,
    ViewportCommand,
};

use crate::{
    backup::{BackupRecord, BackupStore, describe_previous_state},
    export::{self, ExportFormat},
    model::{
        BackupPreviousState, EntryCategory, RegistryHive, ServiceStartMode, SystemSnapshot, TabId,
    },
    paths::VersionCache,
    services::{self, ServiceOpError},
    startup::{self, StartupOpError},
    tasks::{self, TaskOpError},
    ui::{
        self, ACCENT, BORDER, DANGER, MUTED, PANEL, UiAction, WARNING,
        details::show_detail_panel,
        modals::{ModalState, show_modal},
        tabs::{FilterState, show_filter_bar, show_tab_list, show_top_bar},
    },
    win_icons,
};

enum WorkerResult {
    Scanned {
        snapshot: SystemSnapshot,
        backups: Vec<BackupRecord>,
    },
    Mutated {
        outcome: Result<MutationSuccess, MutationError>,
        snapshot: Option<SystemSnapshot>,
        backups: Option<Vec<BackupRecord>>,
    },
}

struct MutationSuccess {
    notice: String,
}

enum MutationError {
    AccessDenied(String),
    Other(String),
}

struct NoticeBanner {
    text: String,
    color: Color32,
    until: Instant,
}

impl NoticeBanner {
    fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            color: ACCENT,
            until: Instant::now() + Duration::from_secs(4),
        }
    }

    fn warn(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            color: WARNING,
            until: Instant::now() + Duration::from_secs(5),
        }
    }

    fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            color: DANGER,
            until: Instant::now() + Duration::from_secs(6),
        }
    }
}

pub struct CleanBootApp {
    active_tab: TabId,
    filters: FilterState,
    snapshot: SystemSnapshot,
    backups: Vec<BackupRecord>,
    backup_store: BackupStore,
    version_cache: Arc<Mutex<VersionCache>>,
    selected_id: Option<String>,
    modal: Option<ModalState>,
    notice: Option<NoticeBanner>,
    elevated: bool,
    worker_rx: Option<mpsc::Receiver<WorkerResult>>,
    busy: bool,
    icons_verified: bool,
    ico_bytes: &'static [u8],
}

impl CleanBootApp {
    pub fn new(ctx: &Context, ico_bytes: &'static [u8]) -> Self {
        ui::apply_theme(ctx);

        let elevated = win_icons::is_elevated();
        let backup_store = BackupStore::for_default_location();
        let backups = backup_store.list().unwrap_or_default();

        let mut app = Self {
            active_tab: TabId::Startup,
            filters: FilterState::default(),
            snapshot: SystemSnapshot::empty(),
            backups,
            backup_store,
            version_cache: Arc::new(Mutex::new(VersionCache::new())),
            selected_id: None,
            modal: None,
            notice: None,
            elevated,
            worker_rx: None,
            busy: false,
            icons_verified: false,
            ico_bytes,
        };
        app.start_scan(ctx);
        app
    }

    fn start_scan(&mut self, ctx: &Context) {
        if self.busy {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        let cache = Arc::clone(&self.version_cache);
        let store = self.backup_store.clone();
        self.worker_rx = Some(rx);
        self.busy = true;

        std::thread::Builder::new()
            .name("cleanboot-scan".into())
            .spawn(move || {
                let snapshot = run_full_scan(&cache);
                let backups = store.list().unwrap_or_default();
                let _ = tx.send(WorkerResult::Scanned { snapshot, backups });
                wake.request_repaint();
            })
            .ok();
    }

    fn poll_worker(&mut self) {
        let Some(rx) = &self.worker_rx else { return };
        let Ok(msg) = rx.try_recv() else { return };
        self.worker_rx = None;
        self.busy = false;

        match msg {
            WorkerResult::Scanned { snapshot, backups } => {
                if !snapshot.warnings.is_empty() && self.notice.is_none() {
                    self.notice = Some(NoticeBanner::warn(snapshot.warnings[0].clone()));
                }
                self.snapshot = snapshot;
                self.backups = backups;
            }
            WorkerResult::Mutated {
                outcome,
                snapshot,
                backups,
            } => {
                if let Some(snap) = snapshot {
                    self.snapshot = snap;
                }
                if let Some(bks) = backups {
                    self.backups = bks;
                }
                match outcome {
                    Ok(ok) => {
                        self.notice = Some(NoticeBanner::info(ok.notice));
                    }
                    Err(MutationError::AccessDenied(msg)) => {
                        self.modal = Some(ModalState::AccessDenied { message: msg });
                    }
                    Err(MutationError::Other(msg)) => {
                        self.notice = Some(NoticeBanner::error(msg));
                    }
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        let (ctrl_f, f5, esc) = ctx.input(|i| {
            (
                i.modifiers.matches_exact(Modifiers::CTRL) && i.key_pressed(Key::F),
                i.key_pressed(Key::F5),
                i.key_pressed(Key::Escape),
            )
        });

        if ctrl_f && self.active_tab != TabId::Backups {
            self.filters.focus_search_once = true;
        }
        if f5 && !self.busy {
            self.start_scan(ctx);
        }
        if esc {
            if self.modal.is_some() {
                self.modal = None;
            } else if !self.filters.search_query.is_empty() {
                self.filters.search_query.clear();
            } else {
                self.selected_id = None;
            }
        }
    }

    fn handle_action(&mut self, ctx: &Context, action: UiAction) {
        match action {
            UiAction::SelectTab(tab) => {
                if self.active_tab != tab {
                    self.active_tab = tab;
                    self.selected_id = None;
                }
            }
            UiAction::Refresh => self.start_scan(ctx),
            UiAction::RelaunchAdmin => match win_icons::relaunch_as_admin() {
                Ok(()) => {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Err(msg) => {
                    self.modal = None;
                    self.notice = Some(NoticeBanner::warn(msg));
                }
            },
            UiAction::Export(fmt) => self.run_export(fmt),
            UiAction::SelectItem(id) => {
                self.selected_id = id;
            }
            UiAction::RequestToggleStartup(id) => {
                if let Some(item) = self.snapshot.startup.iter().find(|i| i.id == id)
                    && item.supports_toggle
                {
                    self.modal = Some(ModalState::ConfirmToggleStartup {
                        item_id: item.id.clone(),
                        name: item.name.clone(),
                        location: item.location_path.clone(),
                        target_enabled: !item.enabled,
                        requires_admin: item.requires_admin,
                    });
                }
            }
            UiAction::RequestToggleTask(id) => {
                if let Some(task) = self.snapshot.tasks.iter().find(|t| t.id == id) {
                    self.modal = Some(ModalState::ConfirmToggleTask {
                        task_id: task.id.clone(),
                        name: task.name.clone(),
                        task_path: task.task_path.clone(),
                        target_enabled: !task.enabled,
                        requires_admin: task.requires_admin,
                    });
                }
            }
            UiAction::RequestServiceMode {
                service_id,
                target_mode,
            } => {
                if let Some(svc) = self.snapshot.services.iter().find(|s| s.id == service_id)
                    && !svc.protected
                    && svc.start_mode.is_configurable()
                {
                    self.modal = Some(ModalState::ConfirmServiceMode {
                        service_id: svc.id.clone(),
                        service_name: svc.service_name.clone(),
                        display_name: svc.display_name.clone(),
                        current_mode: svc.start_mode,
                        target_mode,
                    });
                }
            }
            UiAction::RequestRestoreBackup(path) => {
                if let Some(rec) = self.backups.iter().find(|b| b.file_path == path) {
                    let s = &rec.snapshot;
                    let requires_admin = match &s.previous_state {
                        BackupPreviousState::StartupApproved { hive, .. } => {
                            *hive == RegistryHive::Hklm
                        }
                        BackupPreviousState::ScheduledTask { .. }
                        | BackupPreviousState::WindowsService { .. } => true,
                    };
                    self.modal = Some(ModalState::ConfirmRestore {
                        file_path: rec.file_path.clone(),
                        item_name: s.item_name.clone(),
                        category_label: s.category.label().to_owned(),
                        previous_desc: describe_previous_state(&s.previous_state),
                        requires_admin,
                    });
                }
            }
            UiAction::ConfirmModal => {
                if let Some(modal) = self.modal.take() {
                    self.execute_modal(ctx, modal);
                }
            }
            UiAction::CancelModal => {
                self.modal = None;
            }
            UiAction::CopyText { label, value } => {
                match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(value)) {
                    Ok(()) => {
                        self.notice = Some(NoticeBanner::info(format!(
                            "{label} copiado al portapapeles."
                        )));
                    }
                    Err(err) => {
                        self.notice = Some(NoticeBanner::error(format!(
                            "No se pudo copiar al portapapeles: {err}"
                        )));
                    }
                }
            }
            UiAction::OpenLocation(path) => {
                if let Err(err) = win_icons::open_file_location(&path) {
                    self.notice = Some(NoticeBanner::warn(err));
                }
            }
            UiAction::OpenBackupsFolder => {
                let dir = self.backup_store.dir().to_path_buf();
                if !dir.exists() {
                    let _ = std::fs::create_dir_all(&dir);
                }
                if let Err(err) = win_icons::open_file_location(&dir.to_string_lossy()) {
                    self.notice = Some(NoticeBanner::warn(err));
                }
            }
        }
    }

    fn execute_modal(&mut self, ctx: &Context, modal: ModalState) {
        if self.busy {
            return;
        }
        let cache = Arc::clone(&self.version_cache);
        let store = self.backup_store.clone();
        let wake = ctx.clone();

        match modal {
            ModalState::ConfirmToggleStartup {
                item_id,
                target_enabled,
                ..
            } => {
                let Some(item) = self
                    .snapshot
                    .startup
                    .iter()
                    .find(|i| i.id == item_id)
                    .cloned()
                else {
                    return;
                };
                let (tx, rx) = mpsc::channel();
                self.worker_rx = Some(rx);
                self.busy = true;
                std::thread::spawn(move || {
                    let outcome = apply_startup_toggle(&store, &item, target_enabled);
                    let (snapshot, backups) = if outcome.is_ok() {
                        (
                            Some(run_full_scan(&cache)),
                            Some(store.list().unwrap_or_default()),
                        )
                    } else {
                        (None, None)
                    };
                    let _ = tx.send(WorkerResult::Mutated {
                        outcome,
                        snapshot,
                        backups,
                    });
                    wake.request_repaint();
                });
            }
            ModalState::ConfirmToggleTask {
                task_id,
                target_enabled,
                ..
            } => {
                let Some(task) = self
                    .snapshot
                    .tasks
                    .iter()
                    .find(|t| t.id == task_id)
                    .cloned()
                else {
                    return;
                };
                let (tx, rx) = mpsc::channel();
                self.worker_rx = Some(rx);
                self.busy = true;
                std::thread::spawn(move || {
                    let outcome = apply_task_toggle(&store, &task, target_enabled);
                    let (snapshot, backups) = if outcome.is_ok() {
                        (
                            Some(run_full_scan(&cache)),
                            Some(store.list().unwrap_or_default()),
                        )
                    } else {
                        (None, None)
                    };
                    let _ = tx.send(WorkerResult::Mutated {
                        outcome,
                        snapshot,
                        backups,
                    });
                    wake.request_repaint();
                });
            }
            ModalState::ConfirmServiceMode {
                service_id,
                target_mode,
                ..
            } => {
                let Some(svc) = self
                    .snapshot
                    .services
                    .iter()
                    .find(|s| s.id == service_id)
                    .cloned()
                else {
                    return;
                };
                let (tx, rx) = mpsc::channel();
                self.worker_rx = Some(rx);
                self.busy = true;
                std::thread::spawn(move || {
                    let outcome = apply_service_change(&store, &svc, target_mode);
                    let (snapshot, backups) = if outcome.is_ok() {
                        (
                            Some(run_full_scan(&cache)),
                            Some(store.list().unwrap_or_default()),
                        )
                    } else {
                        (None, None)
                    };
                    let _ = tx.send(WorkerResult::Mutated {
                        outcome,
                        snapshot,
                        backups,
                    });
                    wake.request_repaint();
                });
            }
            ModalState::ConfirmRestore { file_path, .. } => {
                let Some(mut rec) = self
                    .backups
                    .iter()
                    .find(|b| b.file_path == file_path)
                    .cloned()
                else {
                    return;
                };
                let (tx, rx) = mpsc::channel();
                self.worker_rx = Some(rx);
                self.busy = true;
                std::thread::spawn(move || {
                    let outcome = apply_backup_restore(&store, &mut rec);
                    let (snapshot, backups) = if outcome.is_ok() {
                        (
                            Some(run_full_scan(&cache)),
                            Some(store.list().unwrap_or_default()),
                        )
                    } else {
                        (None, None)
                    };
                    let _ = tx.send(WorkerResult::Mutated {
                        outcome,
                        snapshot,
                        backups,
                    });
                    wake.request_repaint();
                });
            }
            ModalState::AccessDenied { .. } => {}
        }
    }

    fn run_export(&mut self, format: ExportFormat) {
        match export::export_with_dialog(&self.snapshot, self.elevated, format) {
            Ok(Some(path)) => {
                self.notice = Some(NoticeBanner::info(format!(
                    "Informe exportado en {}",
                    path.display()
                )));
            }
            Ok(None) => {}
            Err(err) => {
                self.notice = Some(NoticeBanner::error(err));
            }
        }
    }
}

impl eframe::App for CleanBootApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.icons_verified {
            self.icons_verified = win_icons::ensure_window_icons(self.ico_bytes);
        }

        self.poll_worker();
        self.handle_shortcuts(&ctx);

        let mut pending_action = None;

        // Barra superior
        egui::Panel::top("cleanboot_topbar")
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if let Some(a) = show_top_bar(
                    ui,
                    self.active_tab,
                    &self.snapshot,
                    self.backups.len(),
                    self.elevated,
                    self.busy,
                ) {
                    pending_action = Some(a);
                }
                show_filter_bar(ui, self.active_tab, &mut self.filters);
            });

        // Barra inferior de estado (sin repintado en bucle cuando está inactivo)
        egui::Panel::bottom("cleanboot_statusbar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, BORDER))
                    .inner_margin(Margin::symmetric(12, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let active_notice = self.notice.as_ref().filter(|n| {
                        let rem = n.until.saturating_duration_since(Instant::now());
                        if rem.is_zero() {
                            false
                        } else {
                            ctx.request_repaint_after(rem);
                            true
                        }
                    });
                    if let Some(n) = active_notice {
                        ui.label(RichText::new(&n.text).size(12.0).color(n.color));
                    } else if self.busy {
                        ui.label(
                            RichText::new("Consultando sistema en segundo plano...")
                                .size(12.0)
                                .color(ACCENT),
                        );
                    } else {
                        ui.label(
                            RichText::new(
                                "Modo reversible · 0 telemetría · Ctrl+F buscar · F5 actualizar",
                            )
                            .size(11.5)
                            .color(MUTED),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Respaldos: {}",
                                self.backup_store.dir().display()
                            ))
                            .size(11.0)
                            .color(MUTED),
                        );
                    });
                });
            });

        // Panel de detalles lateral cuando estamos en Inicio / Tareas / Servicios
        if self.active_tab != TabId::Backups {
            let panel_width = (ctx.content_rect().width() * 0.34).clamp(295.0, 390.0);
            egui::Panel::right("cleanboot_detail_panel")
                .exact_size(panel_width)
                .frame(egui::Frame::NONE.inner_margin(Margin::same(8)))
                .show(ui, |ui| {
                    if let Some(a) = show_detail_panel(
                        ui,
                        self.active_tab,
                        &self.snapshot,
                        self.selected_id.as_deref(),
                    ) {
                        pending_action = Some(a);
                    }
                });
        }

        // Lista principal
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(Margin::same(10)))
            .show(ui, |ui| {
                if let Some(a) = show_tab_list(
                    ui,
                    self.active_tab,
                    &self.snapshot,
                    &self.backups,
                    &self.backup_store.dir().to_string_lossy(),
                    &self.filters,
                    self.selected_id.as_deref(),
                ) {
                    pending_action = Some(a);
                }
            });

        if let Some(modal) = &self.modal
            && let Some(a) = show_modal(&ctx, modal, self.elevated)
        {
            pending_action = Some(a);
        }

        if let Some(action) = pending_action {
            self.handle_action(&ctx, action);
        }
    }
}

pub(crate) fn run_full_scan(cache: &Arc<Mutex<VersionCache>>) -> SystemSnapshot {
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let (startup, mut warnings) = startup::scan_startup(&mut guard);
    let (tasks, task_warn) = tasks::scan_tasks(&mut guard);
    if let Some(w) = task_warn {
        warnings.push(w);
    }
    let (services, svc_warn) = services::scan_services(&mut guard);
    if let Some(w) = svc_warn {
        warnings.push(w);
    }
    SystemSnapshot {
        startup,
        tasks,
        services,
        warnings,
    }
}

fn apply_startup_toggle(
    store: &BackupStore,
    item: &crate::model::StartupItem,
    target_enabled: bool,
) -> Result<MutationSuccess, MutationError> {
    let Some((hive, approved_subkey, value_name)) = startup::approval_target(item) else {
        return Err(MutationError::Other(
            "Esta entrada no admite activación reversible mediante StartupApproved.".to_owned(),
        ));
    };

    let current_bytes =
        startup::read_approved_value(hive, approved_subkey, value_name).map_err(map_startup_err)?;
    let had_value = current_bytes.is_some();
    let new_bytes = startup::encode_startup_approved(current_bytes.as_deref(), target_enabled);

    let summary = if target_enabled {
        "Deshabilitado -> Habilitado"
    } else {
        "Habilitado -> Deshabilitado"
    };

    // Guardar respaldo ANTES de modificar el registro
    let backup = store
        .create_and_save(
            EntryCategory::Startup,
            item.name.clone(),
            item.location_path.clone(),
            summary,
            BackupPreviousState::StartupApproved {
                hive,
                approved_subkey: approved_subkey.to_owned(),
                value_name: value_name.to_owned(),
                had_value,
                previous_bytes: current_bytes,
            },
        )
        .map_err(MutationError::Other)?;

    if let Err(err) = startup::write_startup_approved(hive, approved_subkey, value_name, &new_bytes)
    {
        store.remove_file(&backup.file_path);
        return Err(map_startup_err(err));
    }

    Ok(MutationSuccess {
        notice: format!(
            "{} {} correctamente (respaldo guardado).",
            item.name,
            if target_enabled {
                "habilitado"
            } else {
                "deshabilitado"
            }
        ),
    })
}

fn apply_task_toggle(
    store: &BackupStore,
    task: &crate::model::TaskItem,
    target_enabled: bool,
) -> Result<MutationSuccess, MutationError> {
    let summary = if target_enabled {
        "Deshabilitada -> Habilitada"
    } else {
        "Habilitada -> Deshabilitada"
    };

    let backup = store
        .create_and_save(
            EntryCategory::Task,
            task.name.clone(),
            task.task_path.clone(),
            summary,
            BackupPreviousState::ScheduledTask {
                task_path: task.task_path.clone(),
                was_enabled: task.enabled,
            },
        )
        .map_err(MutationError::Other)?;

    if let Err(err) = tasks::set_task_enabled(&task.task_path, target_enabled) {
        store.remove_file(&backup.file_path);
        return Err(match err {
            TaskOpError::AccessDenied(msg) => MutationError::AccessDenied(msg),
            TaskOpError::Other(msg) => MutationError::Other(msg),
        });
    }

    Ok(MutationSuccess {
        notice: format!(
            "Tarea {} {} correctamente (respaldo guardado).",
            task.name,
            if target_enabled {
                "habilitada"
            } else {
                "deshabilitada"
            }
        ),
    })
}

fn apply_service_change(
    store: &BackupStore,
    svc: &crate::model::ServiceItem,
    target_mode: ServiceStartMode,
) -> Result<MutationSuccess, MutationError> {
    let summary = format!("{} -> {}", svc.start_mode.label(), target_mode.label());

    let backup = store
        .create_and_save(
            EntryCategory::Service,
            svc.display_name.clone(),
            svc.service_name.clone(),
            summary,
            BackupPreviousState::WindowsService {
                service_name: svc.service_name.clone(),
                previous_start_mode: svc.start_mode,
            },
        )
        .map_err(MutationError::Other)?;

    if let Err(err) = services::set_service_start_mode(
        &svc.service_name,
        target_mode,
        svc.executable_path.as_deref(),
        svc.company.as_deref(),
    ) {
        store.remove_file(&backup.file_path);
        return Err(match err {
            ServiceOpError::AccessDenied(msg) => MutationError::AccessDenied(msg),
            ServiceOpError::Protected(msg) | ServiceOpError::Other(msg) => {
                MutationError::Other(msg)
            }
        });
    }

    Ok(MutationSuccess {
        notice: format!(
            "Servicio {} cambiado a {} (respaldo guardado).",
            svc.display_name,
            target_mode.label()
        ),
    })
}

fn apply_backup_restore(
    store: &BackupStore,
    record: &mut BackupRecord,
) -> Result<MutationSuccess, MutationError> {
    let item_name = record.snapshot.item_name.clone();
    match &record.snapshot.previous_state {
        BackupPreviousState::StartupApproved {
            hive,
            approved_subkey,
            value_name,
            had_value,
            previous_bytes,
        } => {
            startup::restore_startup_approved(
                *hive,
                approved_subkey,
                value_name,
                *had_value,
                previous_bytes.as_deref(),
            )
            .map_err(map_startup_err)?;
        }
        BackupPreviousState::ScheduledTask {
            task_path,
            was_enabled,
        } => {
            tasks::set_task_enabled(task_path, *was_enabled).map_err(|err| match err {
                TaskOpError::AccessDenied(m) => MutationError::AccessDenied(m),
                TaskOpError::Other(m) => MutationError::Other(m),
            })?;
        }
        BackupPreviousState::WindowsService {
            service_name,
            previous_start_mode,
        } => {
            services::set_service_start_mode(service_name, *previous_start_mode, None, None)
                .map_err(|err| match err {
                    ServiceOpError::AccessDenied(m) => MutationError::AccessDenied(m),
                    ServiceOpError::Protected(m) | ServiceOpError::Other(m) => {
                        MutationError::Other(m)
                    }
                })?;
        }
    }

    let _ = store.mark_restored(record);
    Ok(MutationSuccess {
        notice: format!("Estado previo de {item_name} restaurado correctamente."),
    })
}

fn map_startup_err(err: StartupOpError) -> MutationError {
    match err {
        StartupOpError::AccessDenied(msg) => MutationError::AccessDenied(msg),
        StartupOpError::Other(msg) => MutationError::Other(msg),
    }
}
