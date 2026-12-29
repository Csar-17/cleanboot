//! Exportación de informes completos en JSON y Markdown.

use std::{fs, path::PathBuf};

use serde::Serialize;

use crate::{
    backup::current_timestamps,
    model::{BinaryStatus, ServiceItem, StartupItem, SystemSnapshot, TaskItem},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Markdown,
}

#[derive(Serialize)]
pub struct ExportReport<'a> {
    pub generated_at_utc: String,
    pub generated_at_local: String,
    pub elevated: bool,
    pub summary: ExportSummary,
    pub startup: &'a [StartupItem],
    pub tasks: &'a [TaskItem],
    pub services: &'a [ServiceItem],
}

#[derive(Serialize)]
pub struct ExportSummary {
    pub startup_total: usize,
    pub startup_enabled: usize,
    pub tasks_total: usize,
    pub tasks_enabled: usize,
    pub services_total: usize,
    pub services_running: usize,
    pub broken_binaries: usize,
}

impl<'a> ExportReport<'a> {
    pub fn from_snapshot(snapshot: &'a SystemSnapshot, elevated: bool) -> Self {
        let (generated_at_utc, generated_at_local, _) = current_timestamps();
        let broken_binaries = snapshot
            .startup
            .iter()
            .filter(|i| i.binary_status == BinaryStatus::Missing)
            .count()
            + snapshot
                .tasks
                .iter()
                .filter(|t| t.binary_status == BinaryStatus::Missing)
                .count()
            + snapshot
                .services
                .iter()
                .filter(|s| s.binary_status == BinaryStatus::Missing)
                .count();

        let summary = ExportSummary {
            startup_total: snapshot.startup.len(),
            startup_enabled: snapshot.startup.iter().filter(|i| i.enabled).count(),
            tasks_total: snapshot.tasks.len(),
            tasks_enabled: snapshot.tasks.iter().filter(|t| t.enabled).count(),
            services_total: snapshot.services.len(),
            services_running: snapshot
                .services
                .iter()
                .filter(|s| s.run_state == crate::model::ServiceRunState::Running)
                .count(),
            broken_binaries,
        };

        Self {
            generated_at_utc,
            generated_at_local,
            elevated,
            summary,
            startup: &snapshot.startup,
            tasks: &snapshot.tasks,
            services: &snapshot.services,
        }
    }
}

pub fn render_json(report: &ExportReport<'_>) -> Result<String, String> {
    serde_json::to_string_pretty(report)
        .map_err(|err| format!("No se pudo generar el informe JSON: {err}"))
}

pub fn render_markdown(report: &ExportReport<'_>) -> String {
    let mut md = String::with_capacity(4096);
    md.push_str("# Informe de CleanBoot\n\n");
    md.push_str(&format!("- Fecha: `{}`\n", report.generated_at_local));
    md.push_str(&format!(
        "- Permisos: `{}`\n",
        if report.elevated {
            "Administrador"
        } else {
            "Usuario normal"
        }
    ));
    md.push_str(&format!(
        "- Inicio: {} elementos ({} activos)\n",
        report.summary.startup_total, report.summary.startup_enabled
    ));
    md.push_str(&format!(
        "- Tareas programadas: {} elementos ({} activas)\n",
        report.summary.tasks_total, report.summary.tasks_enabled
    ));
    md.push_str(&format!(
        "- Servicios: {} elementos ({} en ejecución)\n",
        report.summary.services_total, report.summary.services_running
    ));
    md.push_str(&format!(
        "- Rutas binarias rotas: {}\n\n",
        report.summary.broken_binaries
    ));

    md.push_str("## Programas de inicio\n\n");
    md.push_str("| Nombre | Origen | Estado | Empresa | Binario | Comando |\n");
    md.push_str("| --- | --- | --- | --- | --- | --- |\n");
    for item in report.startup {
        md.push_str(&format!(
            "| {} | {} | {} | {} | {} | `{}` |\n",
            escape_md(&item.name),
            item.origin.label(),
            if item.enabled {
                "Habilitado"
            } else {
                "Deshabilitado"
            },
            escape_md(item.company.as_deref().unwrap_or("-")),
            item.binary_status.label(),
            escape_md(&item.raw_command),
        ));
    }

    md.push_str("\n## Tareas programadas\n\n");
    md.push_str("| Nombre | Ruta | Estado | Triggers | Empresa | Binario |\n");
    md.push_str("| --- | --- | --- | --- | --- | --- |\n");
    for task in report.tasks {
        let triggers = if task.triggers.is_empty() {
            "-".to_owned()
        } else {
            task.triggers.join(", ")
        };
        md.push_str(&format!(
            "| {} | `{}` | {} | {} | {} | {} |\n",
            escape_md(&task.name),
            escape_md(&task.task_path),
            if task.enabled {
                "Habilitada"
            } else {
                "Deshabilitada"
            },
            escape_md(&triggers),
            escape_md(
                task.company
                    .as_deref()
                    .or(task.author.as_deref())
                    .unwrap_or("-")
            ),
            task.binary_status.label(),
        ));
    }

    md.push_str("\n## Servicios\n\n");
    md.push_str("| Nombre visible | Nombre interno | Estado | Inicio | Empresa | Protección |\n");
    md.push_str("| --- | --- | --- | --- | --- | --- |\n");
    for svc in report.services {
        md.push_str(&format!(
            "| {} | `{}` | {} | {} | {} | {} |\n",
            escape_md(&svc.display_name),
            escape_md(&svc.service_name),
            svc.run_state.label(),
            svc.start_mode.label(),
            escape_md(svc.company.as_deref().unwrap_or("-")),
            if svc.protected { "Protegido" } else { "-" },
        ));
    }

    md
}

fn escape_md(text: &str) -> String {
    text.replace('|', "\\|")
        .replace(['\r', '\n'], " ")
        .replace('`', "'")
}

pub fn export_with_dialog(
    snapshot: &SystemSnapshot,
    elevated: bool,
    format: ExportFormat,
) -> Result<Option<PathBuf>, String> {
    let report = ExportReport::from_snapshot(snapshot, elevated);
    let (default_name, ext_label, ext) = match format {
        ExportFormat::Json => ("cleanboot-informe.json", "JSON", "json"),
        ExportFormat::Markdown => ("cleanboot-informe.md", "Markdown", "md"),
    };

    let Some(dest) = rfd::FileDialog::new()
        .set_title("Exportar informe de CleanBoot")
        .set_file_name(default_name)
        .add_filter(ext_label, &[ext])
        .save_file()
    else {
        return Ok(None);
    };

    let content = match format {
        ExportFormat::Json => render_json(&report)?,
        ExportFormat::Markdown => render_markdown(&report),
    };
    fs::write(&dest, content.as_bytes())
        .map_err(|err| format!("No se pudo guardar el informe en {}: {err}", dest.display()))?;
    Ok(Some(dest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        EntryOrigin, RiskLevel, ServiceRunState, ServiceStartMode, StartupSourceKind,
    };

    #[test]
    fn renders_markdown_and_json_report() {
        let snapshot = SystemSnapshot {
            startup: vec![StartupItem {
                id: "s1".into(),
                name: "MiApp".into(),
                origin: EntryOrigin::Hkcu,
                location_path: r"HKCU\...\Run\MiApp".into(),
                raw_command: r#""C:\Program Files\MiApp\app.exe" --tray"#.into(),
                executable_path: Some(r"C:\Program Files\MiApp\app.exe".into()),
                binary_status: BinaryStatus::Found,
                company: Some("MiEmpresa".into()),
                description: Some("App".into()),
                is_microsoft: false,
                enabled: true,
                supports_toggle: true,
                requires_admin: false,
                risk: RiskLevel::Low,
                source: StartupSourceKind::StartupFolder {
                    file_path: r"C:\test\MiApp.lnk".into(),
                    file_name: "MiApp.lnk".into(),
                    approved_hive: crate::model::RegistryHive::Hkcu,
                    approved_subkey: "StartupFolder".into(),
                },
                approved_bytes: None,
            }],
            tasks: vec![],
            services: vec![ServiceItem {
                id: "svc1".into(),
                service_name: "RpcSs".into(),
                display_name: "Llamada a procedimiento remoto".into(),
                description: None,
                run_state: ServiceRunState::Running,
                start_mode: ServiceStartMode::Automatic,
                raw_command: r"C:\Windows\System32\svchost.exe -k rpcss".into(),
                executable_path: Some(r"C:\Windows\System32\svchost.exe".into()),
                binary_status: BinaryStatus::Found,
                company: Some("Microsoft Corporation".into()),
                file_description: None,
                account: Some("NT AUTHORITY\\NetworkService".into()),
                is_microsoft: true,
                protected: true,
                protection_reason: Some("Servicio esencial".into()),
                requires_admin: true,
                risk: RiskLevel::Protected,
            }],
            warnings: vec![],
        };

        let report = ExportReport::from_snapshot(&snapshot, false);
        let md = render_markdown(&report);
        assert!(md.contains("# Informe de CleanBoot"));
        assert!(md.contains("MiApp"));
        assert!(md.contains("Protegido"));

        let json = render_json(&report).expect("debe renderizar JSON");
        assert!(json.contains("\"startup_total\": 1"));
        assert!(json.contains("\"RpcSs\""));

        let out_md =
            std::env::temp_dir().join(format!("cleanboot_export_{}.md", std::process::id()));
        fs::write(&out_md, md.as_bytes()).expect("debe escribir Markdown en temp");
        let read_back = fs::read_to_string(&out_md).expect("debe leer Markdown");
        assert!(read_back.contains("MiApp"));
        let _ = fs::remove_file(&out_md);
    }
}
