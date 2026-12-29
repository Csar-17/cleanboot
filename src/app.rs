//! Estado principal de CleanBoot: coordinación entre hilo secundario, respaldos e interfaz.

use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align, Color32, Context, Key, Layout, Margin, Modifiers, RichText, Stroke,
    ViewportCommand,
};

use crate::{
    backup::{
        self, BackupRecord, BackupStore, describe_previous_state, move_file_preserving,
        reg_backup_file_path, startup_removed_file_path, xml_backup_file_path,
    },
    export::{self, ExportFormat},
    model::{
        BackupPreviousState, BinaryStatus, EntryCategory, RegistryHive, ServiceStartMode,
        StartupSourceKind, SystemSnapshot, TabId,
    },
    paths::VersionCache,
    services::{self, ServiceOpError},
    startup::{self, StartupOpError},
    suggestions::{self, SuggestionCandidate, SuggestionOp},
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
            UiAction::OpenSuggestions => {
                let report = suggestions::analyze_snapshot(&self.snapshot);
                self.modal = Some(ModalState::Suggestions(report));
            }
            UiAction::ApplySuggestions(selected) => {
                if !selected.is_empty() {
                    let requires_admin = selected.iter().any(|c| c.requires_admin);
                    self.modal = Some(ModalState::ConfirmSuggestionsBatch {
                        selected,
                        requires_admin,
                    });
                }
            }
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
            UiAction::RequestDeleteStartup(id) => {
                if let Some(item) = self.snapshot.startup.iter().find(|i| i.id == id)
                    && item.binary_status == BinaryStatus::Missing
                {
                    let backup_note = match &item.source {
                        StartupSourceKind::StartupFolder { .. } => format!(
                            "Se moverá a {}",
                            backup::startup_removed_dir(self.backup_store.dir()).display()
                        ),
                        StartupSourceKind::RegistryRun { .. } => format!(
                            "Se guardará el valor y clave .reg + JSON en {}",
                            self.backup_store.dir().display()
                        ),
                    };
                    self.modal = Some(ModalState::ConfirmDeleteStartup {
                        item_id: item.id.clone(),
                        name: item.name.clone(),
                        location: item.location_path.clone(),
                        backup_note,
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
            UiAction::RequestDeleteTask(id) => {
                if let Some(task) = self.snapshot.tasks.iter().find(|t| t.id == id)
                    && task.binary_status == BinaryStatus::Missing
                {
                    self.modal = Some(ModalState::ConfirmDeleteTask {
                        task_id: task.id.clone(),
                        name: task.name.clone(),
                        task_path: task.task_path.clone(),
                        backup_note: format!(
                            "Se exportará su XML completo en {}",
                            self.backup_store.dir().display()
                        ),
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
            UiAction::RequestDeleteService(id) => {
                if let Some(svc) = self.snapshot.services.iter().find(|s| s.id == id)
                    && !svc.protected
                    && svc.binary_status == BinaryStatus::Missing
                {
                    self.modal = Some(ModalState::ConfirmDeleteService {
                        service_id: svc.id.clone(),
                        service_name: svc.service_name.clone(),
                        display_name: svc.display_name.clone(),
                        registry_key: services::service_registry_key(&svc.service_name),
                        backup_note: format!(
                            "Se exportará un .reg + snapshot JSON en {}",
                            self.backup_store.dir().display()
                        ),
                    });
                }
            }
            UiAction::RequestRestoreBackup(path) => {
                if let Some(rec) = self.backups.iter().find(|b| b.file_path == path) {
                    let s = &rec.snapshot;
                    let requires_admin = match &s.previous_state {
                        BackupPreviousState::StartupApproved { hive, .. }
                        | BackupPreviousState::DeletedStartupRegistry { hive, .. } => {
                            *hive == RegistryHive::Hklm
                        }
                        BackupPreviousState::DeletedStartupFile { approved_hive, .. } => {
                            *approved_hive == RegistryHive::Hklm
                        }
                        BackupPreviousState::ScheduledTask { .. }
                        | BackupPreviousState::DeletedScheduledTask { .. }
                        | BackupPreviousState::WindowsService { .. }
                        | BackupPreviousState::DeletedService { .. } => true,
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
            ModalState::ConfirmDeleteStartup { item_id, .. } => {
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
                    let outcome = apply_startup_delete(&store, &item);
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
            ModalState::ConfirmDeleteTask { task_id, .. } => {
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
                    let outcome = apply_task_delete(&store, &task);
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
            ModalState::ConfirmDeleteService { service_id, .. } => {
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
                    let outcome = apply_service_delete(&store, &svc);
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
            ModalState::ConfirmSuggestionsBatch { selected, .. } => {
                let snapshot_clone = self.snapshot.clone();
                let (tx, rx) = mpsc::channel();
                self.worker_rx = Some(rx);
                self.busy = true;
                std::thread::spawn(move || {
                    let outcome = apply_suggestions_batch(&store, &snapshot_clone, &selected);
                    let (snapshot, backups) = (
                        Some(run_full_scan(&cache)),
                        Some(store.list().unwrap_or_default()),
                    );
                    let _ = tx.send(WorkerResult::Mutated {
                        outcome,
                        snapshot,
                        backups,
                    });
                    wake.request_repaint();
                });
            }
            ModalState::Suggestions(_) | ModalState::AccessDenied { .. } => {}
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

        if let Some(modal) = &mut self.modal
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
        BackupPreviousState::DeletedStartupRegistry {
            hive,
            run_subkey,
            value_name,
            value_type_expand,
            raw_command,
            approved_subkey,
            had_approved,
            approved_bytes,
            ..
        } => {
            startup::restore_deleted_run_value(
                *hive,
                run_subkey,
                value_name,
                *value_type_expand,
                raw_command,
                approved_subkey.as_deref(),
                *had_approved,
                approved_bytes.as_deref(),
            )
            .map_err(map_startup_err)?;
        }
        BackupPreviousState::DeletedStartupFile {
            original_path,
            moved_backup_path,
            file_name,
            approved_hive,
            approved_subkey,
            had_approved,
            approved_bytes,
        } => {
            let src = Path::new(moved_backup_path);
            let dst = Path::new(original_path);
            if !src.is_file() {
                return Err(MutationError::Other(format!(
                    "No se encontró el archivo respaldado en {moved_backup_path}"
                )));
            }
            move_file_preserving(src, dst).map_err(MutationError::Other)?;
            if *had_approved {
                let _ = startup::restore_startup_approved(
                    *approved_hive,
                    approved_subkey,
                    file_name,
                    true,
                    approved_bytes.as_deref(),
                );
            }
        }
        BackupPreviousState::DeletedScheduledTask {
            task_path,
            xml_backup_file,
        } => {
            tasks::restore_task_from_xml(task_path, Path::new(xml_backup_file)).map_err(|err| {
                match err {
                    TaskOpError::AccessDenied(m) => MutationError::AccessDenied(m),
                    TaskOpError::Other(m) => MutationError::Other(m),
                }
            })?;
        }
        BackupPreviousState::DeletedService {
            reg_backup_file, ..
        } => {
            services::restore_service_from_reg(Path::new(reg_backup_file)).map_err(
                |err| match err {
                    ServiceOpError::AccessDenied(m) => MutationError::AccessDenied(m),
                    ServiceOpError::Protected(m) | ServiceOpError::Other(m) => {
                        MutationError::Other(m)
                    }
                },
            )?;
        }
    }

    let _ = store.mark_restored(record);
    Ok(MutationSuccess {
        notice: format!("Estado previo de {item_name} restaurado correctamente."),
    })
}

fn apply_startup_delete(
    store: &BackupStore,
    item: &crate::model::StartupItem,
) -> Result<MutationSuccess, MutationError> {
    if item.binary_status != BinaryStatus::Missing {
        return Err(MutationError::Other(
            "Solo se permite eliminar entradas cuya ruta ejecutiva no existe.".to_owned(),
        ));
    }

    match &item.source {
        StartupSourceKind::RegistryRun {
            hive,
            run_subkey,
            value_name,
            approved_subkey,
            ..
        } => {
            let (value_type_expand, raw_command) =
                startup::read_run_value_exact(*hive, run_subkey, value_name)
                    .map_err(map_startup_err)?;
            let approved_bytes = approved_subkey.as_deref().and_then(|sub| {
                startup::read_approved_value(*hive, sub, value_name)
                    .ok()
                    .flatten()
            });
            let had_approved = approved_bytes.is_some();
            let backup_id = store.next_backup_id(&item.name);
            let reg_path = reg_backup_file_path(store.dir(), &backup_id);
            startup::export_run_key_reg(*hive, run_subkey, &reg_path).map_err(map_startup_err)?;

            let backup = match store.create_with_id_and_save(
                backup_id,
                EntryCategory::Startup,
                item.name.clone(),
                item.location_path.clone(),
                "Eliminada entrada huérfana de registro",
                BackupPreviousState::DeletedStartupRegistry {
                    hive: *hive,
                    run_subkey: run_subkey.clone(),
                    value_name: value_name.clone(),
                    value_type_expand,
                    raw_command,
                    approved_subkey: approved_subkey.clone(),
                    had_approved,
                    approved_bytes,
                    reg_backup_file: Some(reg_path.to_string_lossy().into_owned()),
                },
            ) {
                Ok(b) => b,
                Err(err) => {
                    store.remove_file(&reg_path);
                    return Err(MutationError::Other(err));
                }
            };

            if let Err(err) = startup::delete_run_value(*hive, run_subkey, value_name) {
                store.remove_file(&backup.file_path);
                store.remove_file(&reg_path);
                return Err(map_startup_err(err));
            }
            Ok(MutationSuccess {
                notice: format!(
                    "Entrada huérfana {} eliminada del registro (respaldo guardado).",
                    item.name
                ),
            })
        }
        StartupSourceKind::StartupFolder {
            file_path,
            file_name,
            approved_hive,
            approved_subkey,
        } => {
            let src = Path::new(file_path);
            if !src.is_file() {
                return Err(MutationError::Other(format!(
                    "El archivo de inicio ya no existe: {file_path}"
                )));
            }
            let approved_bytes =
                startup::read_approved_value(*approved_hive, approved_subkey, file_name)
                    .ok()
                    .flatten();
            let had_approved = approved_bytes.is_some();
            let backup_id = store.next_backup_id(&item.name);
            let dst = startup_removed_file_path(store.dir(), &backup_id, file_name);
            move_file_preserving(src, &dst).map_err(|msg| {
                if msg.to_ascii_lowercase().contains("acceso denegado") {
                    MutationError::AccessDenied(msg)
                } else {
                    MutationError::Other(msg)
                }
            })?;

            if let Err(err) = store.create_with_id_and_save(
                backup_id,
                EntryCategory::Startup,
                item.name.clone(),
                item.location_path.clone(),
                "Movido acceso directo huérfano a backups/startup_removed",
                BackupPreviousState::DeletedStartupFile {
                    original_path: file_path.clone(),
                    moved_backup_path: dst.to_string_lossy().into_owned(),
                    file_name: file_name.clone(),
                    approved_hive: *approved_hive,
                    approved_subkey: approved_subkey.clone(),
                    had_approved,
                    approved_bytes,
                },
            ) {
                let _ = move_file_preserving(&dst, src);
                return Err(MutationError::Other(err));
            }

            Ok(MutationSuccess {
                notice: format!(
                    "{} movido a backups/startup_removed/ (restaurable).",
                    item.name
                ),
            })
        }
    }
}

fn apply_task_delete(
    store: &BackupStore,
    task: &crate::model::TaskItem,
) -> Result<MutationSuccess, MutationError> {
    if task.binary_status != BinaryStatus::Missing {
        return Err(MutationError::Other(
            "Solo se permite eliminar tareas cuya ruta ejecutiva no existe.".to_owned(),
        ));
    }

    let backup_id = store.next_backup_id(&task.name);
    let xml_path = xml_backup_file_path(store.dir(), &backup_id);
    tasks::export_task_xml(&task.task_path, &xml_path).map_err(|err| match err {
        TaskOpError::AccessDenied(m) => MutationError::AccessDenied(m),
        TaskOpError::Other(m) => MutationError::Other(m),
    })?;

    let backup = match store.create_with_id_and_save(
        backup_id,
        EntryCategory::Task,
        task.name.clone(),
        task.task_path.clone(),
        "Eliminada tarea huérfana (XML respaldado)",
        BackupPreviousState::DeletedScheduledTask {
            task_path: task.task_path.clone(),
            xml_backup_file: xml_path.to_string_lossy().into_owned(),
        },
    ) {
        Ok(b) => b,
        Err(err) => {
            store.remove_file(&xml_path);
            return Err(MutationError::Other(err));
        }
    };

    if let Err(err) = tasks::delete_task(&task.task_path) {
        store.remove_file(&backup.file_path);
        store.remove_file(&xml_path);
        return Err(match err {
            TaskOpError::AccessDenied(m) => MutationError::AccessDenied(m),
            TaskOpError::Other(m) => MutationError::Other(m),
        });
    }

    Ok(MutationSuccess {
        notice: format!(
            "Tarea huérfana {} eliminada (XML respaldado en Respaldos).",
            task.name
        ),
    })
}

fn apply_service_delete(
    store: &BackupStore,
    svc: &crate::model::ServiceItem,
) -> Result<MutationSuccess, MutationError> {
    if svc.protected {
        return Err(MutationError::Other(format!(
            "Acción bloqueada: {} es un servicio protegido.",
            svc.service_name
        )));
    }
    if svc.binary_status != BinaryStatus::Missing {
        return Err(MutationError::Other(
            "Solo se permite eliminar servicios huérfanos cuya ruta ejecutiva no existe."
                .to_owned(),
        ));
    }
    if svc.run_state != crate::model::ServiceRunState::Stopped {
        return Err(MutationError::Other(format!(
            "El servicio {} sigue en estado '{}'. Detenlo o deshabilítalo antes de eliminarlo.",
            svc.display_name,
            svc.run_state.label()
        )));
    }

    let backup_id = store.next_backup_id(&svc.service_name);
    let reg_path = reg_backup_file_path(store.dir(), &backup_id);
    services::export_service_registry(&svc.service_name, &reg_path).map_err(|err| match err {
        ServiceOpError::AccessDenied(m) => MutationError::AccessDenied(m),
        ServiceOpError::Protected(m) | ServiceOpError::Other(m) => MutationError::Other(m),
    })?;

    let backup = match store.create_with_id_and_save(
        backup_id,
        EntryCategory::Service,
        svc.display_name.clone(),
        svc.service_name.clone(),
        "Eliminado servicio huérfano (.reg respaldado)",
        BackupPreviousState::DeletedService {
            service_name: svc.service_name.clone(),
            display_name: svc.display_name.clone(),
            reg_backup_file: reg_path.to_string_lossy().into_owned(),
        },
    ) {
        Ok(b) => b,
        Err(err) => {
            store.remove_file(&reg_path);
            return Err(MutationError::Other(err));
        }
    };

    if let Err(err) = services::delete_service(
        &svc.service_name,
        svc.run_state,
        svc.executable_path.as_deref(),
        svc.company.as_deref(),
        svc.start_mode,
    ) {
        store.remove_file(&backup.file_path);
        store.remove_file(&reg_path);
        return Err(match err {
            ServiceOpError::AccessDenied(m) => MutationError::AccessDenied(m),
            ServiceOpError::Protected(m) | ServiceOpError::Other(m) => MutationError::Other(m),
        });
    }

    Ok(MutationSuccess {
        notice: format!(
            "Servicio huérfano {} eliminado (clave .reg respaldada).",
            svc.display_name
        ),
    })
}

fn apply_suggestions_batch(
    store: &BackupStore,
    snapshot: &SystemSnapshot,
    selected: &[SuggestionCandidate],
) -> Result<MutationSuccess, MutationError> {
    let mut ok_count = 0usize;
    let mut errors = Vec::new();
    let mut denied_msg: Option<String> = None;

    for cand in selected {
        let res = match &cand.op {
            SuggestionOp::DeleteOrphan { category, item_id } => match category {
                EntryCategory::Startup => snapshot
                    .startup
                    .iter()
                    .find(|i| &i.id == item_id)
                    .map(|item| apply_startup_delete(store, item))
                    .unwrap_or_else(|| Err(MutationError::Other("Entrada no encontrada.".into()))),
                EntryCategory::Task => snapshot
                    .tasks
                    .iter()
                    .find(|t| &t.id == item_id)
                    .map(|task| apply_task_delete(store, task))
                    .unwrap_or_else(|| Err(MutationError::Other("Tarea no encontrada.".into()))),
                EntryCategory::Service => snapshot
                    .services
                    .iter()
                    .find(|s| &s.id == item_id)
                    .map(|svc| apply_service_delete(store, svc))
                    .unwrap_or_else(|| Err(MutationError::Other("Servicio no encontrado.".into()))),
            },
            SuggestionOp::SetServiceManual { service_id } => snapshot
                .services
                .iter()
                .find(|s| &s.id == service_id)
                .map(|svc| apply_service_change(store, svc, ServiceStartMode::Manual))
                .unwrap_or_else(|| Err(MutationError::Other("Servicio no encontrado.".into()))),
            SuggestionOp::DisableService { service_id } => snapshot
                .services
                .iter()
                .find(|s| &s.id == service_id)
                .map(|svc| apply_service_change(store, svc, ServiceStartMode::Disabled))
                .unwrap_or_else(|| Err(MutationError::Other("Servicio no encontrado.".into()))),
            SuggestionOp::DisableTask { task_id } => snapshot
                .tasks
                .iter()
                .find(|t| &t.id == task_id)
                .map(|task| apply_task_toggle(store, task, false))
                .unwrap_or_else(|| Err(MutationError::Other("Tarea no encontrada.".into()))),
        };

        match res {
            Ok(_) => ok_count += 1,
            Err(MutationError::AccessDenied(m)) => {
                if denied_msg.is_none() {
                    denied_msg = Some(m);
                }
            }
            Err(MutationError::Other(m)) => errors.push(format!("{}: {m}", cand.title)),
        }
    }

    if let Some(m) = denied_msg {
        if ok_count == 0 {
            return Err(MutationError::AccessDenied(m));
        }
        return Err(MutationError::AccessDenied(format!(
            "Se aplicaron {ok_count} cambios, pero uno requirió Administrador: {m}"
        )));
    }
    if !errors.is_empty() {
        return Err(MutationError::Other(format!(
            "Aplicados {ok_count}/{} cambios. Errores: {}",
            selected.len(),
            errors.join(" | ")
        )));
    }

    Ok(MutationSuccess {
        notice: format!(
            "Sugerencias aplicadas: {ok_count} cambios completados (con respaldo individual previo)."
        ),
    })
}

fn map_startup_err(err: StartupOpError) -> MutationError {
    match err {
        StartupOpError::AccessDenied(msg) => MutationError::AccessDenied(msg),
        StartupOpError::Other(msg) => MutationError::Other(msg),
    }
}
