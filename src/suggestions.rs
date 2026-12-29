//! Motor transparente de Sugerencias basado en `data/services_db.json` (sin telemetría ni cambios silenciosos).

use serde::{Deserialize, Serialize};

use crate::model::{
    BinaryStatus, EntryCategory, ServiceItem, ServiceRunState, ServiceStartMode, SystemSnapshot,
    TaskItem,
};

const SERVICES_DB_RAW: &str = include_str!("../data/services_db.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CatalogTargetType {
    #[serde(rename = "Servicio")]
    #[default]
    Service,
    #[serde(rename = "Tarea")]
    Task,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CatalogAction {
    #[default]
    Mantener,
    Manual,
    Deshabilitar,
    EliminarSiNoSeUsa,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CatalogRisk {
    Seguro,
    Depende,
    #[serde(rename = "Crítico")]
    Critico,
}

impl CatalogRisk {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Seguro => "Seguro",
            Self::Depende => "Depende",
            Self::Critico => "Crítico",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct CatalogEntry {
    pub nombre: String,
    #[serde(default)]
    pub tipo: CatalogTargetType,
    #[serde(default)]
    pub patron: Option<String>,
    #[serde(default)]
    pub categoria: Option<String>,
    pub descripcion: String,
    pub impacto: String,
    #[serde(default)]
    pub accion_sugerida: CatalogAction,
    pub riesgo: CatalogRisk,
    #[serde(default)]
    pub nota_efecto_secundario: Option<String>,
    #[serde(default)]
    pub es_actualizador: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SuggestionOp {
    DeleteOrphan {
        category: EntryCategory,
        item_id: String,
    },
    SetServiceManual {
        service_id: String,
    },
    DisableService {
        service_id: String,
    },
    DisableTask {
        task_id: String,
    },
}

impl SuggestionOp {
    pub const fn action_label(&self) -> &'static str {
        match self {
            Self::DeleteOrphan { .. } => "Eliminar (con respaldo)",
            Self::SetServiceManual { .. } => "Cambiar a Manual",
            Self::DisableService { .. } | Self::DisableTask { .. } => "Deshabilitar",
        }
    }
}

#[derive(Clone, Debug)]
pub struct SuggestionCandidate {
    pub title: String,
    pub subtitle: String,
    pub category_label: String,
    pub current_state: String,
    pub description: String,
    pub side_effect_note: String,
    pub risk: CatalogRisk,
    pub requires_admin: bool,
    pub op: SuggestionOp,
    pub checked: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SuggestionsReport {
    pub group_a_orphans: Vec<SuggestionCandidate>,
    pub group_b_curated: Vec<SuggestionCandidate>,
    pub manual_stopped_count: usize,
}

impl SuggestionsReport {
    pub fn total_checked(&self) -> usize {
        self.group_a_orphans
            .iter()
            .chain(self.group_b_curated.iter())
            .filter(|c| c.checked)
            .count()
    }

    pub fn any_checked_requires_admin(&self) -> bool {
        self.group_a_orphans
            .iter()
            .chain(self.group_b_curated.iter())
            .any(|c| c.checked && c.requires_admin)
    }

    pub fn checked_ops(&self) -> Vec<SuggestionCandidate> {
        self.group_a_orphans
            .iter()
            .chain(self.group_b_curated.iter())
            .filter(|c| c.checked)
            .cloned()
            .collect()
    }
}

pub fn load_catalog() -> Vec<CatalogEntry> {
    serde_json::from_str(SERVICES_DB_RAW).unwrap_or_default()
}

/// Analiza los datos ya cargados en memoria sin realizar consultas lentas ni modificar el sistema.
pub fn analyze_snapshot(snapshot: &SystemSnapshot) -> SuggestionsReport {
    let catalog = load_catalog();
    analyze_with_catalog(snapshot, &catalog)
}

pub fn analyze_with_catalog(
    snapshot: &SystemSnapshot,
    catalog: &[CatalogEntry],
) -> SuggestionsReport {
    let mut group_a = Vec::new();
    let mut group_b = Vec::new();
    let mut manual_stopped_count = 0usize;

    // Grupo A: Inicio con ruta rota
    for item in &snapshot.startup {
        if item.binary_status == BinaryStatus::Missing {
            group_a.push(SuggestionCandidate {
                title: item.name.clone(),
                subtitle: format!(
                    "{} · {}",
                    item.origin.label(),
                    item.executable_path.as_deref().unwrap_or(&item.raw_command)
                ),
                category_label: format!("Huérfano ({})", item.origin.label()),
                current_state: if item.enabled {
                    "Habilitado · No encontrado".to_owned()
                } else {
                    "Deshabilitado · No encontrado".to_owned()
                },
                description: format!(
                    "Entrada de inicio cuya ruta no existe en disco: {}",
                    item.location_path
                ),
                side_effect_note:
                    "Se guardará copia previa en Respaldos antes de eliminar esta entrada huérfana."
                        .to_owned(),
                risk: CatalogRisk::Seguro,
                requires_admin: item.requires_admin,
                op: SuggestionOp::DeleteOrphan {
                    category: EntryCategory::Startup,
                    item_id: item.id.clone(),
                },
                checked: false,
            });
        }
    }

    // Tareas: Grupo A (no internas con ruta rota) y Grupo B (activas en catálogo)
    for task in &snapshot.tasks {
        if task.binary_status == BinaryStatus::Missing && !task.is_windows_internal {
            group_a.push(SuggestionCandidate {
                title: task.name.clone(),
                subtitle: format!(
                    "{} · {}",
                    task.task_path,
                    task.executable_path.as_deref().unwrap_or(&task.raw_command)
                ),
                category_label: "Huérfano (Tarea)".to_owned(),
                current_state: if task.enabled {
                    "Habilitada · No encontrado".to_owned()
                } else {
                    "Deshabilitada · No encontrado".to_owned()
                },
                description: "Tarea programada cuyo ejecutable ya no existe en disco.".to_owned(),
                side_effect_note: "Se exportará su definición XML a Respaldos antes de eliminarla."
                    .to_owned(),
                risk: CatalogRisk::Seguro,
                requires_admin: task.requires_admin,
                op: SuggestionOp::DeleteOrphan {
                    category: EntryCategory::Task,
                    item_id: task.id.clone(),
                },
                checked: false,
            });
            continue;
        }

        if let Some(candidate) = evaluate_task_catalog(task, catalog) {
            group_b.push(candidate);
        }
    }

    // Servicios: Grupo A (no protegidos con ruta rota) y Grupo B (curados en catálogo)
    for svc in &snapshot.services {
        if svc.protected {
            continue;
        }

        if svc.binary_status == BinaryStatus::Missing {
            group_a.push(SuggestionCandidate {
                title: svc.display_name.clone(),
                subtitle: format!(
                    "{} · {}",
                    svc.service_name,
                    svc.executable_path.as_deref().unwrap_or(&svc.raw_command)
                ),
                category_label: "Huérfano (Servicio)".to_owned(),
                current_state: format!("{} · {}", svc.start_mode.label(), svc.run_state.label()),
                description:
                    "Servicio cuyo ejecutable ya no existe en disco (residuo de desinstalación)."
                        .to_owned(),
                side_effect_note: if svc.run_state == ServiceRunState::Stopped {
                    "Se exportará la clave del registro a .reg antes de borrar el servicio."
                        .to_owned()
                } else {
                    "Sigue en ejecución; detenlo o deshabilítalo antes de intentar eliminarlo."
                        .to_owned()
                },
                risk: CatalogRisk::Depende,
                requires_admin: true,
                op: SuggestionOp::DeleteOrphan {
                    category: EntryCategory::Service,
                    item_id: svc.id.clone(),
                },
                checked: false,
            });
            continue;
        }

        if svc.start_mode == ServiceStartMode::Manual && svc.run_state == ServiceRunState::Stopped {
            manual_stopped_count += 1;
        }

        if let Some(candidate) = evaluate_service_catalog(svc, catalog) {
            group_b.push(candidate);
        }
    }

    SuggestionsReport {
        group_a_orphans: group_a,
        group_b_curated: group_b,
        manual_stopped_count,
    }
}

fn evaluate_service_catalog(
    svc: &ServiceItem,
    catalog: &[CatalogEntry],
) -> Option<SuggestionCandidate> {
    if svc.protected || !svc.start_mode.is_configurable() {
        return None;
    }
    if svc.start_mode == ServiceStartMode::Disabled {
        return None;
    }

    let entry = catalog
        .iter()
        .find(|e| e.tipo == CatalogTargetType::Service && service_matches_entry(svc, e))?;

    if entry.riesgo == CatalogRisk::Critico || entry.accion_sugerida == CatalogAction::Mantener {
        return None;
    }

    let is_manual_stopped =
        svc.start_mode == ServiceStartMode::Manual && svc.run_state == ServiceRunState::Stopped;

    // Nunca sugerir deshabilitar servicios que ya están en Manual + Detenido,
    // salvo actualizadores explícitos marcados para deshabilitar.
    if is_manual_stopped
        && !(entry.es_actualizador && entry.accion_sugerida == CatalogAction::Deshabilitar)
    {
        return None;
    }

    let op = match entry.accion_sugerida {
        CatalogAction::Mantener => return None,
        CatalogAction::Manual | CatalogAction::EliminarSiNoSeUsa => {
            if matches!(
                svc.start_mode,
                ServiceStartMode::Automatic | ServiceStartMode::AutomaticDelayed
            ) {
                SuggestionOp::SetServiceManual {
                    service_id: svc.id.clone(),
                }
            } else {
                return None;
            }
        }
        CatalogAction::Deshabilitar => {
            if matches!(
                svc.start_mode,
                ServiceStartMode::Automatic | ServiceStartMode::AutomaticDelayed
            ) || entry.es_actualizador
            {
                SuggestionOp::DisableService {
                    service_id: svc.id.clone(),
                }
            } else {
                return None;
            }
        }
    };

    let side_effect = entry
        .nota_efecto_secundario
        .as_deref()
        .unwrap_or(&entry.impacto)
        .to_owned();

    Some(SuggestionCandidate {
        title: svc.display_name.clone(),
        subtitle: svc.service_name.clone(),
        category_label: entry
            .categoria
            .clone()
            .unwrap_or_else(|| "Servicio".to_owned()),
        current_state: format!("{} · {}", svc.start_mode.label(), svc.run_state.label()),
        description: entry.descripcion.clone(),
        side_effect_note: side_effect,
        risk: entry.riesgo,
        requires_admin: true,
        op,
        checked: false,
    })
}

fn evaluate_task_catalog(task: &TaskItem, catalog: &[CatalogEntry]) -> Option<SuggestionCandidate> {
    if !task.enabled || task.is_windows_internal {
        return None;
    }
    let entry = catalog
        .iter()
        .find(|e| e.tipo == CatalogTargetType::Task && task_matches_entry(task, e))?;

    if entry.riesgo == CatalogRisk::Critico || entry.accion_sugerida == CatalogAction::Mantener {
        return None;
    }

    let side_effect = entry
        .nota_efecto_secundario
        .as_deref()
        .unwrap_or(&entry.impacto)
        .to_owned();

    Some(SuggestionCandidate {
        title: task.name.clone(),
        subtitle: task.task_path.clone(),
        category_label: entry
            .categoria
            .clone()
            .unwrap_or_else(|| "Tarea".to_owned()),
        current_state: "Habilitada".to_owned(),
        description: entry.descripcion.clone(),
        side_effect_note: side_effect,
        risk: entry.riesgo,
        requires_admin: task.requires_admin,
        op: SuggestionOp::DisableTask {
            task_id: task.id.clone(),
        },
        checked: false,
    })
}

fn service_matches_entry(svc: &ServiceItem, entry: &CatalogEntry) -> bool {
    let pattern = entry.patron.as_deref().unwrap_or(&entry.nombre);
    wildcard_match_ci(pattern, &svc.service_name) || wildcard_match_ci(pattern, &svc.display_name)
}

fn task_matches_entry(task: &TaskItem, entry: &CatalogEntry) -> bool {
    let pattern = entry.patron.as_deref().unwrap_or(&entry.nombre);
    wildcard_match_ci(pattern, &task.task_path) || wildcard_match_ci(pattern, &task.name)
}

/// Coincidencia simple con comodines `*` insensible a mayúsculas.
pub fn wildcard_match_ci(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RiskLevel;

    fn sample_service(
        name: &str,
        start_mode: ServiceStartMode,
        run_state: ServiceRunState,
        binary_status: BinaryStatus,
        protected: bool,
    ) -> ServiceItem {
        ServiceItem {
            id: format!("service:{name}"),
            service_name: name.to_owned(),
            display_name: name.to_owned(),
            description: None,
            run_state,
            start_mode,
            raw_command: r"C:\Apps\svc.exe".to_owned(),
            executable_path: Some(r"C:\Apps\svc.exe".to_owned()),
            binary_status,
            company: Some("Vendor".to_owned()),
            file_description: None,
            account: None,
            is_microsoft: false,
            protected,
            protection_reason: protected.then(|| "Protegido".to_owned()),
            requires_admin: true,
            risk: if protected {
                RiskLevel::Protected
            } else {
                RiskLevel::Medium
            },
        }
    }

    #[test]
    fn classifies_orphans_in_group_a_never_protects_and_skips_manual_stopped() {
        let mut snap = SystemSnapshot::empty();
        // 1) Huérfano -> debe entrar en Grupo A
        snap.services.push(sample_service(
            "OrphanAppSvc",
            ServiceStartMode::Manual,
            ServiceRunState::Stopped,
            BinaryStatus::Missing,
            false,
        ));
        // 2) Servicio en Manual + Detenido en catálogo -> NO debe marcarse para deshabilitar
        snap.services.push(sample_service(
            "BEService",
            ServiceStartMode::Manual,
            ServiceRunState::Stopped,
            BinaryStatus::Found,
            false,
        ));
        snap.services.push(sample_service(
            "DiagTrack",
            ServiceStartMode::Manual,
            ServiceRunState::Stopped,
            BinaryStatus::Found,
            false,
        ));
        // 3) Servicio protegido incluso con binario Missing -> NUNCA entra en Sugerencias
        snap.services.push(sample_service(
            "RpcSs",
            ServiceStartMode::Automatic,
            ServiceRunState::Running,
            BinaryStatus::Missing,
            true,
        ));
        // 4) Servicio Automático + En ejecución con recomendación -> entra en Grupo B desmarcado
        snap.services.push(sample_service(
            "SysMain",
            ServiceStartMode::Automatic,
            ServiceRunState::Running,
            BinaryStatus::Found,
            false,
        ));
        // 5) Actualizador explícito en Manual + Detenido -> permitido en Grupo B desmarcado
        snap.services.push(sample_service(
            "OverwolfUpdater",
            ServiceStartMode::Manual,
            ServiceRunState::Stopped,
            BinaryStatus::Found,
            false,
        ));

        let report = analyze_snapshot(&snap);

        assert_eq!(report.group_a_orphans.len(), 1);
        assert_eq!(report.group_a_orphans[0].title, "OrphanAppSvc");
        assert!(matches!(
            report.group_a_orphans[0].op,
            SuggestionOp::DeleteOrphan { .. }
        ));

        assert_eq!(report.manual_stopped_count, 3);
        assert!(
            report
                .group_b_curated
                .iter()
                .all(|c| c.title != "BEService" && c.title != "DiagTrack" && c.title != "RpcSs")
        );
        assert!(report.group_b_curated.iter().all(|c| !c.checked));
        assert!(report.group_b_curated.iter().any(|c| c.title == "SysMain"
            && c.op
                == SuggestionOp::SetServiceManual {
                    service_id: "service:SysMain".into()
                }));
        assert!(
            report
                .group_b_curated
                .iter()
                .any(|c| c.title == "OverwolfUpdater")
        );
    }
}
