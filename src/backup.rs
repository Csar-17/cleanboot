//! Respaldos JSON automáticos y reversibles antes de modificar cualquier elemento.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::model::{
    BackupPreviousState, BackupSnapshot, EntryCategory, RegistryHive, ServiceStartMode,
};

static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct BackupRecord {
    pub file_path: PathBuf,
    pub snapshot: BackupSnapshot,
}

#[derive(Clone, Debug)]
pub struct BackupStore {
    dir: PathBuf,
}

impl BackupStore {
    pub fn for_default_location() -> Self {
        Self::new(resolve_backup_dir())
    }

    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Guarda un snapshot JSON ligero con el estado previo y devuelve la ruta escrita.
    pub fn save_snapshot(&self, snapshot: &BackupSnapshot) -> Result<PathBuf, String> {
        fs::create_dir_all(&self.dir).map_err(|err| {
            format!(
                "No se pudo crear la carpeta de respaldos ({}): {err}",
                self.dir.display()
            )
        })?;

        let file_name = format!("{}.json", sanitize_filename(&snapshot.id));
        let dest = self.dir.join(file_name);
        let json = serde_json::to_string_pretty(snapshot)
            .map_err(|err| format!("Error al serializar respaldo JSON: {err}"))?;
        write_atomic(&dest, json.as_bytes())?;
        Ok(dest)
    }

    /// Genera un identificador único de respaldo para coordinar JSON y archivos auxiliares (`.reg`/`.xml`).
    pub fn next_backup_id(&self, item_name: &str) -> String {
        let (_, _, file_stamp) = current_timestamps();
        let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
        let slug = sanitize_slug(item_name);
        format!("{file_stamp}-{seq:03}-{slug}")
    }

    /// Crea y guarda un snapshot nuevo generando ID y marcas de tiempo automáticamente.
    pub fn create_and_save(
        &self,
        category: EntryCategory,
        item_name: impl Into<String>,
        target_id: impl Into<String>,
        change_summary: impl Into<String>,
        previous_state: BackupPreviousState,
    ) -> Result<BackupRecord, String> {
        let item_name = item_name.into();
        let id = self.next_backup_id(&item_name);
        self.create_with_id_and_save(
            id,
            category,
            item_name,
            target_id,
            change_summary,
            previous_state,
        )
    }

    /// Crea y guarda un snapshot reutilizando un ID ya reservado para exportar `.reg` o `.xml`.
    pub fn create_with_id_and_save(
        &self,
        id: String,
        category: EntryCategory,
        item_name: impl Into<String>,
        target_id: impl Into<String>,
        change_summary: impl Into<String>,
        previous_state: BackupPreviousState,
    ) -> Result<BackupRecord, String> {
        let item_name = item_name.into();
        let (created_at_utc, created_at_local, _) = current_timestamps();
        let snapshot = BackupSnapshot {
            id,
            created_at_utc,
            created_at_local,
            category,
            item_name,
            target_id: target_id.into(),
            change_summary: change_summary.into(),
            previous_state,
            restored_at: None,
        };
        let file_path = self.save_snapshot(&snapshot)?;
        Ok(BackupRecord {
            file_path,
            snapshot,
        })
    }

    /// Lista todos los snapshots JSON válidos en la carpeta, ordenados del más reciente al más antiguo.
    pub fn list(&self) -> Result<Vec<BackupRecord>, String> {
        if !self.dir.exists() {
            return Ok(Vec::new());
        }
        let read_dir = fs::read_dir(&self.dir).map_err(|err| {
            format!(
                "No se pudo leer la carpeta de respaldos ({}): {err}",
                self.dir.display()
            )
        })?;

        let mut records = Vec::new();
        for entry in read_dir.flatten() {
            let path = entry.path();
            let is_json = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"));
            if !is_json || !path.is_file() {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(snapshot) = serde_json::from_str::<BackupSnapshot>(&raw)
            {
                records.push(BackupRecord {
                    file_path: path,
                    snapshot,
                });
            }
        }
        records.sort_by(|a, b| b.snapshot.id.cmp(&a.snapshot.id));
        Ok(records)
    }

    /// Elimina un archivo de respaldo si la operación del sistema falló antes de aplicar cambios.
    pub fn remove_file(&self, path: &Path) {
        let _ = fs::remove_file(path);
    }

    /// Marca un respaldo existente como restaurado en su archivo JSON.
    pub fn mark_restored(&self, record: &mut BackupRecord) -> Result<(), String> {
        let (_, local, _) = current_timestamps();
        record.snapshot.restored_at = Some(local);
        let json = serde_json::to_string_pretty(&record.snapshot)
            .map_err(|err| format!("Error al actualizar respaldo JSON: {err}"))?;
        write_atomic(&record.file_path, json.as_bytes())
    }
}

/// Resuelve `./backups/` si existe un archivo `portable` junto al `.exe`, o `%APPDATA%\cleanboot\backups\`.
pub fn resolve_backup_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
        && exe_dir.join("portable").is_file()
    {
        return exe_dir.join("backups");
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("cleanboot").join("backups");
    }
    PathBuf::from("backups")
}

/// Describe el estado previo guardado en un respaldo para mostrarlo en la UI y diálogos.
pub fn describe_previous_state(state: &BackupPreviousState) -> String {
    match state {
        BackupPreviousState::StartupApproved {
            hive,
            approved_subkey,
            value_name,
            had_value,
            previous_bytes,
        } => {
            let mode = match previous_bytes.as_deref() {
                Some(bytes) if !bytes.is_empty() && (bytes[0] & 1) == 1 => "Deshabilitado",
                _ if *had_value => "Habilitado",
                _ => "Habilitado (sin entrada previa en StartupApproved)",
            };
            let scope = match hive {
                RegistryHive::Hkcu => "HKCU",
                RegistryHive::Hklm => "HKLM",
            };
            format!("{mode} · {scope}\\{approved_subkey}\\{value_name}")
        }
        BackupPreviousState::ScheduledTask {
            task_path,
            was_enabled,
        } => {
            let state_str = if *was_enabled {
                "Habilitada"
            } else {
                "Deshabilitada"
            };
            format!("{state_str} · Tarea {task_path}")
        }
        BackupPreviousState::WindowsService {
            service_name,
            previous_start_mode,
        } => format!(
            "{} · Servicio {service_name}",
            ServiceStartMode::label(*previous_start_mode)
        ),
        BackupPreviousState::DeletedStartupRegistry {
            hive,
            run_subkey,
            value_name,
            raw_command,
            ..
        } => format!(
            "Recrear valor {}\\{run_subkey}\\{value_name} ({raw_command})",
            hive.short_name()
        ),
        BackupPreviousState::DeletedStartupFile {
            original_path,
            moved_backup_path,
            ..
        } => format!("Devolver {moved_backup_path} -> {original_path}"),
        BackupPreviousState::DeletedScheduledTask {
            task_path,
            xml_backup_file,
        } => format!("Recrear tarea {task_path} desde {xml_backup_file}"),
        BackupPreviousState::DeletedService {
            service_name,
            reg_backup_file,
            ..
        } => format!("Importar servicio {service_name} desde {reg_backup_file}"),
    }
}

pub fn reg_backup_file_path(backups_dir: &Path, backup_id: &str) -> PathBuf {
    backups_dir.join(format!("{}.reg", sanitize_filename(backup_id)))
}

pub fn xml_backup_file_path(backups_dir: &Path, backup_id: &str) -> PathBuf {
    backups_dir.join(format!("{}.xml", sanitize_filename(backup_id)))
}

pub fn startup_removed_dir(backups_dir: &Path) -> PathBuf {
    backups_dir.join("startup_removed")
}

pub fn startup_removed_file_path(backups_dir: &Path, backup_id: &str, file_name: &str) -> PathBuf {
    let safe_name: String = file_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    startup_removed_dir(backups_dir).join(format!("{}_{}", sanitize_filename(backup_id), safe_name))
}

/// Mueve un archivo entre carpetas o unidades usando copia + borrado si `rename` cruza discos.
pub fn move_file_preserving(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            format!(
                "No se pudo crear la carpeta destino ({}): {err}",
                parent.display()
            )
        })?;
    }
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            if rename_err.kind() == std::io::ErrorKind::PermissionDenied {
                return Err(format!(
                    "Acceso denegado al mover {}: {rename_err}",
                    src.display()
                ));
            }
            fs::copy(src, dst).map_err(|copy_err| {
                format!(
                    "No se pudo respaldar el archivo {} en {}: {copy_err}",
                    src.display(),
                    dst.display()
                )
            })?;
            fs::remove_file(src).map_err(|rm_err| {
                let _ = fs::remove_file(dst);
                format!(
                    "No se pudo mover {} (error al quitar origen): {rm_err}",
                    src.display()
                )
            })?;
            Ok(())
        }
    }
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = dest.with_extension("json.tmp");
    fs::write(&tmp, bytes).map_err(|err| {
        format!(
            "No se pudo escribir respaldo temporal ({}): {err}",
            tmp.display()
        )
    })?;
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp, dest).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("No se pudo guardar respaldo ({}): {err}", dest.display())
    })
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn sanitize_slug(name: &str) -> String {
    let mut slug: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    if slug.is_empty() {
        slug.push_str("entrada");
    }
    slug
}

/// Devuelve `(utc_iso, local_display, file_stamp)` sin dependencias externas.
pub fn current_timestamps() -> (String, String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (uy, um, ud, uh, umin, us) = civil_datetime_from_unix(secs);
    let utc_iso = format!("{uy:04}-{um:02}-{ud:02}T{uh:02}:{umin:02}:{us:02}Z");

    #[cfg(windows)]
    let (ly, lm, ld, lh, lmin, ls) = local_datetime_win32();
    #[cfg(not(windows))]
    let (ly, lm, ld, lh, lmin, ls) = (uy, um, ud, uh, umin, us);

    let local_display = format!("{ly:04}-{lm:02}-{ld:02} {lh:02}:{lmin:02}:{ls:02}");
    let file_stamp = format!("{ly:04}{lm:02}{ld:02}-{lh:02}{lmin:02}{ls:02}");
    (utc_iso, local_display, file_stamp)
}

#[cfg(windows)]
fn local_datetime_win32() -> (i64, u32, u32, u32, u32, u32) {
    use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};

    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    (
        i64::from(st.wYear),
        u32::from(st.wMonth),
        u32::from(st.wDay),
        u32::from(st.wHour),
        u32::from(st.wMinute),
        u32::from(st.wSecond),
    )
}

/// Conversión civil desde segundos Unix (algoritmo de Howard Hinnant).
fn civil_datetime_from_unix(unix_secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = unix_secs.div_euclid(86_400);
    let rem = unix_secs.rem_euclid(86_400);
    let hour = (rem / 3_600) as u32;
    let min = ((rem % 3_600) / 60) as u32;
    let sec = (rem % 60) as u32;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = i64::from(yoe) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m, d, hour, min, sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cleanboot_test_{tag}_{}_{}",
            std::process::id(),
            NEXT_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saves_lists_and_marks_restored_json_backup() {
        let dir = temp_test_dir("backup");
        let store = BackupStore::new(dir.clone());

        let mut rec = store
            .create_and_save(
                EntryCategory::Startup,
                "Discord",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Discord",
                "Habilitado -> Deshabilitado",
                BackupPreviousState::StartupApproved {
                    hive: RegistryHive::Hkcu,
                    approved_subkey:
                        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
                            .to_owned(),
                    value_name: "Discord".to_owned(),
                    had_value: true,
                    previous_bytes: Some(vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
                },
            )
            .expect("debe guardar respaldo JSON");

        assert!(rec.file_path.is_file());
        let listed = store.list().expect("debe listar respaldos");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].snapshot.item_name, "Discord");
        assert!(listed[0].snapshot.restored_at.is_none());

        store
            .mark_restored(&mut rec)
            .expect("debe marcar respaldo como restaurado");
        let reloaded = store.list().expect("debe recargar respaldos");
        assert!(reloaded[0].snapshot.restored_at.is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn civil_epoch_formats_expected_date() {
        assert_eq!(
            civil_datetime_from_unix(1_700_000_000),
            (2023, 11, 14, 22, 13, 20)
        );
    }

    #[test]
    fn generates_delete_backup_paths_and_moves_startup_files_reversibly() {
        let dir = temp_test_dir("delete_paths");
        let backups_dir = dir.join("backups");
        let id = "20261229-001-TestItem";

        assert_eq!(
            reg_backup_file_path(&backups_dir, id),
            backups_dir.join("20261229-001-TestItem.reg")
        );
        assert_eq!(
            xml_backup_file_path(&backups_dir, id),
            backups_dir.join("20261229-001-TestItem.xml")
        );
        let moved = startup_removed_file_path(&backups_dir, id, "Orphan App.lnk");
        assert_eq!(
            moved,
            backups_dir
                .join("startup_removed")
                .join("20261229-001-TestItem_Orphan App.lnk")
        );

        let src = dir.join("Orphan App.lnk");
        fs::write(&src, b"dummy").unwrap();
        move_file_preserving(&src, &moved).expect("debe mover a startup_removed");
        assert!(!src.exists());
        assert!(moved.is_file());

        move_file_preserving(&moved, &src).expect("debe restaurar al origen");
        assert!(src.is_file());
        assert!(!moved.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
