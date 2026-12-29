//! Modelos de datos compartidos entre los analizadores de Windows, respaldos e interfaz.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TabId {
    Startup,
    Tasks,
    Services,
    Backups,
}

impl TabId {
    pub const ALL: [Self; 4] = [Self::Startup, Self::Tasks, Self::Services, Self::Backups];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Startup => "Inicio",
            Self::Tasks => "Tareas",
            Self::Services => "Servicios",
            Self::Backups => "Respaldos",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterChip {
    All,
    Active,
    Disabled,
    ThirdParty,
    BrokenPaths,
    RequiresAdmin,
}

impl FilterChip {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Active,
        Self::Disabled,
        Self::ThirdParty,
        Self::BrokenPaths,
        Self::RequiresAdmin,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::Active => "Activos",
            Self::Disabled => "Deshabilitados",
            Self::ThirdParty => "Terceros",
            Self::BrokenPaths => "Rutas rotas",
            Self::RequiresAdmin => "Requiere admin",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BinaryStatus {
    Found,
    Missing,
    NotApplicable,
}

impl BinaryStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Found => "OK",
            Self::Missing => "No encontrado",
            Self::NotApplicable => "No aplica",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Protected,
}

impl RiskLevel {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Low => "Bajo",
            Self::Medium => "Medio",
            Self::High => "Alto",
            Self::Protected => "Protegido",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegistryHive {
    Hkcu,
    Hklm,
}

impl RegistryHive {
    pub const fn short_name(self) -> &'static str {
        match self {
            Self::Hkcu => "HKCU",
            Self::Hklm => "HKLM",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryOrigin {
    Hkcu,
    Hklm,
    Folder,
    Task,
    Service,
}

impl EntryOrigin {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hkcu => "HKCU",
            Self::Hklm => "HKLM",
            Self::Folder => "Carpeta",
            Self::Task => "Tarea",
            Self::Service => "Servicio",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupSourceKind {
    RegistryRun {
        hive: RegistryHive,
        run_subkey: String,
        value_name: String,
        approved_subkey: Option<String>,
        is_run_once: bool,
    },
    StartupFolder {
        file_path: String,
        file_name: String,
        approved_hive: RegistryHive,
        approved_subkey: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub origin: EntryOrigin,
    pub location_path: String,
    pub raw_command: String,
    pub executable_path: Option<String>,
    pub binary_status: BinaryStatus,
    pub company: Option<String>,
    pub description: Option<String>,
    pub is_microsoft: bool,
    pub enabled: bool,
    pub supports_toggle: bool,
    pub requires_admin: bool,
    pub risk: RiskLevel,
    pub source: StartupSourceKind,
    pub approved_bytes: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskItem {
    pub id: String,
    pub name: String,
    pub task_path: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub triggers: Vec<String>,
    pub raw_command: String,
    pub executable_path: Option<String>,
    pub binary_status: BinaryStatus,
    pub company: Option<String>,
    pub file_description: Option<String>,
    pub is_microsoft: bool,
    pub is_windows_internal: bool,
    pub enabled: bool,
    pub hidden: bool,
    pub requires_admin: bool,
    pub risk: RiskLevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServiceRunState {
    Running,
    Stopped,
    StartPending,
    StopPending,
    Paused,
    Other(u32),
}

impl ServiceRunState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "En ejecución",
            Self::Stopped => "Detenido",
            Self::StartPending => "Iniciando",
            Self::StopPending => "Deteniendo",
            Self::Paused => "Pausado",
            Self::Other(_) => "Otro",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServiceStartMode {
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
    Boot,
    System,
    Unknown(u32),
}

impl ServiceStartMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automático",
            Self::AutomaticDelayed => "Automático (retrasado)",
            Self::Manual => "Manual",
            Self::Disabled => "Deshabilitado",
            Self::Boot => "Arranque (Boot)",
            Self::System => "Sistema",
            Self::Unknown(_) => "Desconocido",
        }
    }

    pub const fn is_enabled_at_boot(self) -> bool {
        matches!(
            self,
            Self::Automatic | Self::AutomaticDelayed | Self::Boot | Self::System
        )
    }

    pub const fn is_configurable(self) -> bool {
        matches!(
            self,
            Self::Automatic | Self::AutomaticDelayed | Self::Manual | Self::Disabled
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServiceItem {
    pub id: String,
    pub service_name: String,
    pub display_name: String,
    pub description: Option<String>,
    pub run_state: ServiceRunState,
    pub start_mode: ServiceStartMode,
    pub raw_command: String,
    pub executable_path: Option<String>,
    pub binary_status: BinaryStatus,
    pub company: Option<String>,
    pub file_description: Option<String>,
    pub account: Option<String>,
    pub is_microsoft: bool,
    pub protected: bool,
    pub protection_reason: Option<String>,
    pub requires_admin: bool,
    pub risk: RiskLevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryCategory {
    Startup,
    Task,
    Service,
}

impl EntryCategory {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Startup => "Inicio",
            Self::Task => "Tarea",
            Self::Service => "Servicio",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum BackupPreviousState {
    StartupApproved {
        hive: RegistryHive,
        approved_subkey: String,
        value_name: String,
        had_value: bool,
        previous_bytes: Option<Vec<u8>>,
    },
    ScheduledTask {
        task_path: String,
        was_enabled: bool,
    },
    WindowsService {
        service_name: String,
        previous_start_mode: ServiceStartMode,
    },
    DeletedStartupRegistry {
        hive: RegistryHive,
        run_subkey: String,
        value_name: String,
        value_type_expand: bool,
        raw_command: String,
        approved_subkey: Option<String>,
        had_approved: bool,
        approved_bytes: Option<Vec<u8>>,
        reg_backup_file: Option<String>,
    },
    DeletedStartupFile {
        original_path: String,
        moved_backup_path: String,
        file_name: String,
        approved_hive: RegistryHive,
        approved_subkey: String,
        had_approved: bool,
        approved_bytes: Option<Vec<u8>>,
    },
    DeletedScheduledTask {
        task_path: String,
        xml_backup_file: String,
    },
    DeletedService {
        service_name: String,
        display_name: String,
        reg_backup_file: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupSnapshot {
    pub id: String,
    pub created_at_utc: String,
    pub created_at_local: String,
    pub category: EntryCategory,
    pub item_name: String,
    pub target_id: String,
    pub change_summary: String,
    pub previous_state: BackupPreviousState,
    #[serde(default)]
    pub restored_at: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SystemSnapshot {
    pub startup: Vec<StartupItem>,
    pub tasks: Vec<TaskItem>,
    pub services: Vec<ServiceItem>,
    pub warnings: Vec<String>,
}

impl SystemSnapshot {
    pub fn empty() -> Self {
        Self {
            startup: Vec::new(),
            tasks: Vec::new(),
            services: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

/// Comprueba si un texto coincide con la consulta de búsqueda (insensible a mayúsculas).
pub fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    haystack.to_lowercase().contains(needle_lower)
}

/// Campos comunes usados por los filtros y vistas de tabla.
pub struct EntryFilterView<'a> {
    pub name: &'a str,
    pub secondary: &'a str,
    pub company: Option<&'a str>,
    pub command: &'a str,
    pub location: &'a str,
    pub active: bool,
    pub disabled: bool,
    pub is_microsoft: bool,
    pub hide_microsoft_match: bool,
    pub binary_status: BinaryStatus,
    pub requires_admin: bool,
}

impl<'a> EntryFilterView<'a> {
    pub fn matches(&self, query_lower: &str, chip: FilterChip, hide_microsoft: bool) -> bool {
        if hide_microsoft && self.hide_microsoft_match {
            return false;
        }
        let chip_ok = match chip {
            FilterChip::All => true,
            FilterChip::Active => self.active,
            FilterChip::Disabled => self.disabled,
            FilterChip::ThirdParty => !self.is_microsoft,
            FilterChip::BrokenPaths => self.binary_status == BinaryStatus::Missing,
            FilterChip::RequiresAdmin => self.requires_admin,
        };
        if !chip_ok {
            return false;
        }
        if query_lower.is_empty() {
            return true;
        }
        contains_ascii_ci(self.name, query_lower)
            || contains_ascii_ci(self.secondary, query_lower)
            || self
                .company
                .is_some_and(|c| contains_ascii_ci(c, query_lower))
            || contains_ascii_ci(self.command, query_lower)
            || contains_ascii_ci(self.location, query_lower)
    }
}

impl StartupItem {
    pub fn filter_view(&self) -> EntryFilterView<'_> {
        EntryFilterView {
            name: &self.name,
            secondary: self.description.as_deref().unwrap_or(""),
            company: self.company.as_deref(),
            command: &self.raw_command,
            location: &self.location_path,
            active: self.enabled,
            disabled: !self.enabled,
            is_microsoft: self.is_microsoft,
            hide_microsoft_match: self.is_microsoft,
            binary_status: self.binary_status,
            requires_admin: self.requires_admin,
        }
    }
}

impl TaskItem {
    pub fn filter_view(&self) -> EntryFilterView<'_> {
        EntryFilterView {
            name: &self.name,
            secondary: self.description.as_deref().unwrap_or(""),
            company: self.company.as_deref().or(self.author.as_deref()),
            command: &self.raw_command,
            location: &self.task_path,
            active: self.enabled,
            disabled: !self.enabled,
            is_microsoft: self.is_microsoft,
            hide_microsoft_match: self.is_windows_internal || self.is_microsoft,
            binary_status: self.binary_status,
            requires_admin: self.requires_admin,
        }
    }
}

impl ServiceItem {
    pub fn filter_view(&self) -> EntryFilterView<'_> {
        EntryFilterView {
            name: &self.display_name,
            secondary: &self.service_name,
            company: self.company.as_deref(),
            command: &self.raw_command,
            location: &self.service_name,
            active: self.run_state == ServiceRunState::Running
                || self.start_mode.is_enabled_at_boot(),
            disabled: self.start_mode == ServiceStartMode::Disabled,
            is_microsoft: self.is_microsoft,
            hide_microsoft_match: self.is_microsoft,
            binary_status: self.binary_status,
            requires_admin: self.requires_admin,
        }
    }
}
