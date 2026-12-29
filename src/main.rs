//! Punto de entrada binario de CleanBoot; inicializa ventana ligera con `glow` e ícono nativo.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    process::ExitCode,
    sync::{Arc, Mutex},
};

use eframe::egui;

mod app;
mod backup;
mod export;
mod model;
mod paths;
mod services;
mod startup;
mod suggestions;
mod tasks;
mod ui;
mod win_icons;

const EMBEDDED_ICO: &[u8] = include_bytes!("../assets/icon.ico");

fn print_counts_readonly() -> ExitCode {
    let cache = Arc::new(Mutex::new(paths::VersionCache::new()));
    let snap = app::run_full_scan(&cache);
    let backups = backup::BackupStore::for_default_location()
        .list()
        .map_or(0, |b| b.len());

    let startup_active = snap.startup.iter().filter(|i| i.enabled).count();
    let startup_broken = snap
        .startup
        .iter()
        .filter(|i| i.binary_status == model::BinaryStatus::Missing)
        .count();

    let tasks_active = snap.tasks.iter().filter(|t| t.enabled).count();
    let tasks_visible_default = snap
        .tasks
        .iter()
        .filter(|t| !(t.is_windows_internal || t.is_microsoft))
        .count();

    let services_running = snap
        .services
        .iter()
        .filter(|s| s.run_state == model::ServiceRunState::Running)
        .count();
    let services_protected = snap.services.iter().filter(|s| s.protected).count();
    let services_visible_default = snap.services.iter().filter(|s| !s.is_microsoft).count();
    let suggestions = suggestions::analyze_snapshot(&snap);

    println!(
        "{}",
        serde_json::json!({
            "elevated": win_icons::is_elevated(),
            "inicio": {
                "total": snap.startup.len(),
                "activos": startup_active,
                "deshabilitados": snap.startup.len() - startup_active,
                "rutas_rotas": startup_broken,
            },
            "tareas": {
                "total": snap.tasks.len(),
                "activas": tasks_active,
                "terceros_visibles_por_defecto": tasks_visible_default,
            },
            "servicios": {
                "total": snap.services.len(),
                "en_ejecucion": services_running,
                "protegidos": services_protected,
                "terceros_visibles_por_defecto": services_visible_default,
            },
            "sugerencias": {
                "manual_detenido_sin_cambios": suggestions.manual_stopped_count,
                "grupo_a_huerfanos": suggestions.group_a_orphans.iter().map(|c| serde_json::json!({
                    "titulo": c.title,
                    "categoria": c.category_label,
                    "subtitulo": c.subtitle,
                    "accion": c.op.action_label(),
                })).collect::<Vec<_>>(),
                "grupo_b_curados": suggestions.group_b_curated.iter().map(|c| serde_json::json!({
                    "titulo": c.title,
                    "categoria": c.category_label,
                    "estado_actual": c.current_state,
                    "accion": c.op.action_label(),
                    "riesgo": c.risk.label(),
                    "efecto": c.side_effect_note,
                })).collect::<Vec<_>>(),
            },
            "respaldos": backups,
            "avisos": snap.warnings,
        })
    );
    ExitCode::SUCCESS
}

fn run_app() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(win_icons::APP_TITLE)
        .with_inner_size([1160.0, 740.0])
        .with_min_inner_size([820.0, 520.0])
        .with_resizable(true);

    if let Some(icon) = win_icons::load_viewport_icon(EMBEDDED_ICO) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        win_icons::APP_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(app::CleanBootApp::new(&cc.egui_ctx, EMBEDDED_ICO)))),
    )
}

fn main() -> ExitCode {
    if std::env::args_os().skip(1).any(|a| a == "--counts") {
        return print_counts_readonly();
    }
    match run_app() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error al iniciar CleanBoot: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_ico_contains_all_six_standard_32bit_sizes() {
        let entries = win_icons::parse_ico_entries(EMBEDDED_ICO);
        let sizes: Vec<(u32, u32, u16)> =
            entries.iter().map(|&(w, h, bpp, _)| (w, h, bpp)).collect();
        for expected in [16_u32, 24, 32, 48, 64, 256] {
            assert!(
                sizes.contains(&(expected, expected, 32)),
                "Falta tamaño {expected}x{expected} 32-bit en assets/icon.ico: {sizes:?}"
            );
        }
        let icon = win_icons::load_viewport_icon(EMBEDDED_ICO)
            .expect("El ícono de ventana debe decodificarse");
        assert_eq!((icon.width, icon.height), (64, 64));
        assert!(icon.rgba.as_chunks::<4>().0.iter().any(|px| px[3] == 255));
    }
}
