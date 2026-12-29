//! Lectura y activación/desactivación reversible de elementos de inicio (Registro Run y carpetas Startup).

use std::path::PathBuf;

use crate::{
    model::{EntryOrigin, RegistryHive, RiskLevel, StartupItem, StartupSourceKind},
    paths::{VersionCache, expand_env_vars, resolve_shortcut},
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_WOW64_SUBKEY: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";

const APPROVED_RUN_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_RUN32_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
const APPROVED_FOLDER_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";

const STARTUP_FOLDER_EXTS: &[&str] = &["lnk", "exe", "bat", "cmd", "vbs"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupOpError {
    AccessDenied(String),
    Other(String),
}

/// Determina si un blob binario de `StartupApproved` representa un estado habilitado.
///
/// En Windows, el byte 0 tiene valor par (`0x02`, `0x06`, etc.) cuando está habilitado
/// y valor impar (`0x03`, `0x07`, etc.) cuando está deshabilitado.
pub fn is_approved_enabled(blob: Option<&[u8]>) -> bool {
    match blob {
        Some(bytes) if !bytes.is_empty() => (bytes[0] & 1) == 0,
        _ => true,
    }
}

/// Codifica un blob de 12 bytes para `StartupApproved`, preservando los bytes de timestamp (`4..12`).
pub fn encode_startup_approved(existing: Option<&[u8]>, enabled: bool) -> [u8; 12] {
    let mut out = [0u8; 12];
    if let Some(prev) = existing {
        let len = prev.len().min(12);
        out[..len].copy_from_slice(&prev[..len]);
    } else {
        out[0] = 0x02;
    }
    let base = if out[0] == 0 { 0x02 } else { out[0] };
    out[0] = if enabled { base & !1 } else { base | 1 };
    out
}

pub fn scan_startup(cache: &mut VersionCache) -> (Vec<StartupItem>, Vec<String>) {
    let mut items = Vec::new();
    let mut warnings = Vec::new();

    #[cfg(windows)]
    {
        let registry_sources = [
            (
                RegistryHive::Hkcu,
                RUN_SUBKEY,
                Some(APPROVED_RUN_SUBKEY),
                false,
                EntryOrigin::Hkcu,
                false,
            ),
            (
                RegistryHive::Hkcu,
                RUN_ONCE_SUBKEY,
                None,
                true,
                EntryOrigin::Hkcu,
                false,
            ),
            (
                RegistryHive::Hklm,
                RUN_SUBKEY,
                Some(APPROVED_RUN_SUBKEY),
                false,
                EntryOrigin::Hklm,
                true,
            ),
            (
                RegistryHive::Hklm,
                RUN_ONCE_SUBKEY,
                None,
                true,
                EntryOrigin::Hklm,
                true,
            ),
            (
                RegistryHive::Hklm,
                RUN_WOW64_SUBKEY,
                Some(APPROVED_RUN32_SUBKEY),
                false,
                EntryOrigin::Hklm,
                true,
            ),
        ];

        for (hive, subkey, approved_subkey, is_run_once, origin, requires_admin) in registry_sources
        {
            let approved_map = approved_subkey
                .map(|sub| read_approved_map(hive, sub))
                .unwrap_or_default();

            match read_run_values(hive, subkey) {
                Ok(values) => {
                    for (name, raw_cmd) in values {
                        let approved_bytes = approved_map
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(&name))
                            .map(|(_, v)| v.clone());
                        let enabled = if is_run_once {
                            true
                        } else {
                            is_approved_enabled(approved_bytes.as_deref())
                        };
                        let inspected = cache.inspect_command(&raw_cmd);
                        let location_path = format!(r"{}\{}\{}", hive.short_name(), subkey, name);
                        let risk = compute_startup_risk(
                            inspected.is_microsoft,
                            requires_admin,
                            inspected.status,
                        );
                        items.push(StartupItem {
                            id: format!("startup:{location_path}"),
                            name: name.clone(),
                            origin,
                            location_path,
                            raw_command: raw_cmd,
                            executable_path: inspected.executable_path,
                            binary_status: inspected.status,
                            company: inspected.company,
                            description: inspected.file_description,
                            is_microsoft: inspected.is_microsoft,
                            enabled,
                            supports_toggle: !is_run_once,
                            requires_admin,
                            risk,
                            source: StartupSourceKind::RegistryRun {
                                hive,
                                run_subkey: subkey.to_owned(),
                                value_name: name,
                                approved_subkey: approved_subkey.map(str::to_owned),
                                is_run_once,
                            },
                            approved_bytes,
                        });
                    }
                }
                Err(err) => warnings.push(err),
            }
        }

        let folder_sources = [
            (resolve_user_startup_dir(), RegistryHive::Hkcu, false),
            (resolve_common_startup_dir(), RegistryHive::Hklm, true),
        ];

        for (dir_opt, hive, requires_admin) in folder_sources {
            let Some(dir) = dir_opt else { continue };
            if !dir.exists() {
                continue;
            }
            let approved_map = read_approved_map(hive, APPROVED_FOLDER_SUBKEY);
            match std::fs::read_dir(&dir) {
                Ok(entries) => {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if !path.is_file() {
                            continue;
                        }
                        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                            continue;
                        };
                        if !STARTUP_FOLDER_EXTS
                            .iter()
                            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
                        {
                            continue;
                        }
                        let file_name = entry.file_name().to_string_lossy().into_owned();
                        let display_name = path
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| file_name.clone());

                        let (raw_command, inspected) = if ext.eq_ignore_ascii_case("lnk") {
                            if let Some((target, args)) = resolve_shortcut(&path) {
                                let target_str = target.to_string_lossy().into_owned();
                                let full_cmd = if args.is_empty() {
                                    format!("\"{target_str}\"")
                                } else {
                                    format!("\"{target_str}\" {args}")
                                };
                                let info = cache.inspect_resolved_path(target_str);
                                (full_cmd, info)
                            } else {
                                let p_str = path.to_string_lossy().into_owned();
                                let info = cache.inspect_resolved_path(p_str.clone());
                                (p_str, info)
                            }
                        } else {
                            let p_str = path.to_string_lossy().into_owned();
                            let info = cache.inspect_resolved_path(p_str.clone());
                            (p_str, info)
                        };

                        let approved_bytes = approved_map
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(&file_name))
                            .map(|(_, v)| v.clone());
                        let enabled = is_approved_enabled(approved_bytes.as_deref());
                        let location_path = path.to_string_lossy().into_owned();
                        let risk = compute_startup_risk(
                            inspected.is_microsoft,
                            requires_admin,
                            inspected.status,
                        );
                        items.push(StartupItem {
                            id: format!("startup:folder:{location_path}"),
                            name: display_name,
                            origin: EntryOrigin::Folder,
                            location_path: location_path.clone(),
                            raw_command,
                            executable_path: inspected.executable_path,
                            binary_status: inspected.status,
                            company: inspected.company,
                            description: inspected.file_description,
                            is_microsoft: inspected.is_microsoft,
                            enabled,
                            supports_toggle: true,
                            requires_admin,
                            risk,
                            source: StartupSourceKind::StartupFolder {
                                file_path: location_path,
                                file_name,
                                approved_hive: hive,
                                approved_subkey: APPROVED_FOLDER_SUBKEY.to_owned(),
                            },
                            approved_bytes,
                        });
                    }
                }
                Err(err) => warnings.push(format!(
                    "No se pudo leer la carpeta de inicio ({}): {err}",
                    dir.display()
                )),
            }
        }
    }

    #[cfg(not(windows))]
    let _ = (cache, &mut warnings);

    items.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.location_path.cmp(&b.location_path))
    });
    (items, warnings)
}

fn compute_startup_risk(
    is_microsoft: bool,
    requires_admin: bool,
    status: crate::model::BinaryStatus,
) -> RiskLevel {
    if status == crate::model::BinaryStatus::Missing {
        return RiskLevel::Low;
    }
    if is_microsoft && requires_admin {
        RiskLevel::Medium
    } else {
        RiskLevel::Low
    }
}

/// Extrae los parámetros de `StartupApproved` para respaldar y aplicar el cambio.
pub fn approval_target(item: &StartupItem) -> Option<(RegistryHive, &str, &str)> {
    match &item.source {
        StartupSourceKind::RegistryRun {
            hive,
            value_name,
            approved_subkey: Some(subkey),
            is_run_once: false,
            ..
        } => Some((*hive, subkey.as_str(), value_name.as_str())),
        StartupSourceKind::StartupFolder {
            file_name,
            approved_hive,
            approved_subkey,
            ..
        } => Some((*approved_hive, approved_subkey.as_str(), file_name.as_str())),
        _ => None,
    }
}

#[cfg(windows)]
pub fn read_approved_value(
    hive: RegistryHive,
    approved_subkey: &str,
    value_name: &str,
) -> Result<Option<Vec<u8>>, StartupOpError> {
    let map = read_approved_map(hive, approved_subkey);
    Ok(map
        .into_iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(value_name))
        .map(|(_, v)| v))
}

#[cfg(not(windows))]
pub fn read_approved_value(
    _hive: RegistryHive,
    _approved_subkey: &str,
    _value_name: &str,
) -> Result<Option<Vec<u8>>, StartupOpError> {
    Ok(None)
}

#[cfg(windows)]
pub fn write_startup_approved(
    hive: RegistryHive,
    approved_subkey: &str,
    value_name: &str,
    bytes: &[u8],
) -> Result<(), StartupOpError> {
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS},
        System::Registry::{
            HKEY, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_BINARY, REG_OPTION_NON_VOLATILE, RegCloseKey,
            RegCreateKeyExW, RegSetValueExW,
        },
    };

    let root = hkey_from_hive(hive);
    let subkey_w = crate::paths::to_wide(approved_subkey);
    let mut handle: HKEY = ptr::null_mut();
    let create_status = unsafe {
        RegCreateKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            ptr::null(),
            &mut handle,
            ptr::null_mut(),
        )
    };
    if create_status != ERROR_SUCCESS {
        return Err(map_reg_error(
            "RegCreateKeyExW",
            approved_subkey,
            create_status,
        ));
    }
    struct Guard(HKEY);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { RegCloseKey(self.0) };
            }
        }
    }
    let _guard = Guard(handle);

    let name_w = crate::paths::to_wide(value_name);
    let len = u32::try_from(bytes.len())
        .map_err(|_| StartupOpError::Other("Valor binario demasiado grande.".to_owned()))?;
    let set_status =
        unsafe { RegSetValueExW(handle, name_w.as_ptr(), 0, REG_BINARY, bytes.as_ptr(), len) };
    if set_status == ERROR_ACCESS_DENIED {
        return Err(StartupOpError::AccessDenied(format!(
            "Acceso denegado al modificar {}\\{approved_subkey}\\{value_name}.",
            hive.short_name()
        )));
    }
    if set_status != ERROR_SUCCESS {
        return Err(map_reg_error("RegSetValueExW", value_name, set_status));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn write_startup_approved(
    _hive: RegistryHive,
    _approved_subkey: &str,
    _value_name: &str,
    _bytes: &[u8],
) -> Result<(), StartupOpError> {
    Err(StartupOpError::Other(
        "Solo disponible en Windows.".to_owned(),
    ))
}

#[cfg(windows)]
pub fn restore_startup_approved(
    hive: RegistryHive,
    approved_subkey: &str,
    value_name: &str,
    had_value: bool,
    previous_bytes: Option<&[u8]>,
) -> Result<(), StartupOpError> {
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY, KEY_SET_VALUE, KEY_WOW64_64KEY, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
        },
    };

    if had_value {
        let bytes = previous_bytes.unwrap_or(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        return write_startup_approved(hive, approved_subkey, value_name, bytes);
    }

    let root = hkey_from_hive(hive);
    let subkey_w = crate::paths::to_wide(approved_subkey);
    let mut handle: HKEY = ptr::null_mut();
    let open_status = unsafe {
        RegOpenKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut handle,
        )
    };
    if open_status == ERROR_FILE_NOT_FOUND || open_status == ERROR_PATH_NOT_FOUND {
        return Ok(());
    }
    if open_status != ERROR_SUCCESS {
        return Err(map_reg_error("RegOpenKeyExW", approved_subkey, open_status));
    }
    struct Guard(HKEY);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { RegCloseKey(self.0) };
            }
        }
    }
    let _guard = Guard(handle);

    let name_w = crate::paths::to_wide(value_name);
    let del_status = unsafe { RegDeleteValueW(handle, name_w.as_ptr()) };
    if del_status == ERROR_SUCCESS || del_status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(map_reg_error("RegDeleteValueW", value_name, del_status))
    }
}

#[cfg(not(windows))]
pub fn restore_startup_approved(
    _hive: RegistryHive,
    _approved_subkey: &str,
    _value_name: &str,
    _had_value: bool,
    _previous_bytes: Option<&[u8]>,
) -> Result<(), StartupOpError> {
    Err(StartupOpError::Other(
        "Solo disponible en Windows.".to_owned(),
    ))
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Construye los argumentos para exportar la clave del registro de inicio antes de borrar un valor.
pub fn reg_export_args(
    hive: RegistryHive,
    subkey: &str,
    dest_reg: &std::path::Path,
) -> Vec<String> {
    vec![
        "export".to_owned(),
        format!(r"{}\{subkey}", hive.short_name()),
        dest_reg.to_string_lossy().into_owned(),
        "/y".to_owned(),
    ]
}

#[cfg(windows)]
pub fn export_run_key_reg(
    hive: RegistryHive,
    subkey: &str,
    dest_reg: &std::path::Path,
) -> Result<(), StartupOpError> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    if let Some(parent) = dest_reg.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let args = reg_export_args(hive, subkey, dest_reg);
    let output = Command::new("reg.exe")
        .args(&args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| {
            StartupOpError::Other(format!("No se pudo ejecutar reg.exe export: {err}"))
        })?;
    if !output.status.success() || !dest_reg.is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(StartupOpError::Other(format!(
            "Error al exportar respaldo .reg de {}\\{subkey}: {} {}",
            hive.short_name(),
            stderr.trim(),
            stdout.trim()
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn export_run_key_reg(
    _hive: RegistryHive,
    _subkey: &str,
    _dest_reg: &std::path::Path,
) -> Result<(), StartupOpError> {
    Err(StartupOpError::Other(
        "Solo disponible en Windows.".to_owned(),
    ))
}

#[cfg(windows)]
pub fn read_run_value_exact(
    hive: RegistryHive,
    subkey: &str,
    value_name: &str,
) -> Result<(bool, String), StartupOpError> {
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS},
        System::Registry::{
            HKEY, KEY_READ, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW,
            RegQueryValueExW,
        },
    };

    let root = hkey_from_hive(hive);
    let subkey_w = crate::paths::to_wide(subkey);
    let mut handle: HKEY = ptr::null_mut();
    let open_status = unsafe {
        RegOpenKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut handle,
        )
    };
    if open_status != ERROR_SUCCESS {
        return Err(map_reg_error("RegOpenKeyExW", subkey, open_status));
    }
    struct Guard(HKEY);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { RegCloseKey(self.0) };
            }
        }
    }
    let _guard = Guard(handle);

    let name_w = crate::paths::to_wide(value_name);
    let mut val_type = 0u32;
    let mut needed = 0u32;
    let q1 = unsafe {
        RegQueryValueExW(
            handle,
            name_w.as_ptr(),
            ptr::null(),
            &mut val_type,
            ptr::null_mut(),
            &mut needed,
        )
    };
    if q1 != ERROR_SUCCESS && q1 != ERROR_MORE_DATA {
        return Err(map_reg_error("RegQueryValueExW", value_name, q1));
    }
    let mut buf = vec![0u8; (needed as usize).max(2)];
    let mut read_len = buf.len() as u32;
    let q2 = unsafe {
        RegQueryValueExW(
            handle,
            name_w.as_ptr(),
            ptr::null(),
            &mut val_type,
            buf.as_mut_ptr(),
            &mut read_len,
        )
    };
    if q2 != ERROR_SUCCESS {
        return Err(map_reg_error("RegQueryValueExW", value_name, q2));
    }
    if val_type != REG_SZ && val_type != REG_EXPAND_SZ {
        return Err(StartupOpError::Other(format!(
            "El valor {value_name} no es de tipo REG_SZ/REG_EXPAND_SZ."
        )));
    }
    let byte_slice = &buf[..(read_len as usize).min(buf.len())];
    let u16s: Vec<u16> = byte_slice
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let trimmed = u16s.strip_suffix(&[0]).unwrap_or(&u16s);
    Ok((val_type == REG_EXPAND_SZ, String::from_utf16_lossy(trimmed)))
}

#[cfg(not(windows))]
pub fn read_run_value_exact(
    _hive: RegistryHive,
    _subkey: &str,
    _value_name: &str,
) -> Result<(bool, String), StartupOpError> {
    Err(StartupOpError::Other(
        "Solo disponible en Windows.".to_owned(),
    ))
}

#[cfg(windows)]
pub fn delete_run_value(
    hive: RegistryHive,
    subkey: &str,
    value_name: &str,
) -> Result<(), StartupOpError> {
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY, KEY_SET_VALUE, KEY_WOW64_64KEY, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
        },
    };

    let root = hkey_from_hive(hive);
    let subkey_w = crate::paths::to_wide(subkey);
    let mut handle: HKEY = ptr::null_mut();
    let open_status = unsafe {
        RegOpenKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut handle,
        )
    };
    if open_status != ERROR_SUCCESS {
        return Err(map_reg_error("RegOpenKeyExW", subkey, open_status));
    }
    struct Guard(HKEY);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { RegCloseKey(self.0) };
            }
        }
    }
    let _guard = Guard(handle);

    let name_w = crate::paths::to_wide(value_name);
    let del_status = unsafe { RegDeleteValueW(handle, name_w.as_ptr()) };
    if del_status == ERROR_SUCCESS || del_status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(map_reg_error("RegDeleteValueW", value_name, del_status))
    }
}

#[cfg(not(windows))]
pub fn delete_run_value(
    _hive: RegistryHive,
    _subkey: &str,
    _value_name: &str,
) -> Result<(), StartupOpError> {
    Err(StartupOpError::Other(
        "Solo disponible en Windows.".to_owned(),
    ))
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub fn restore_deleted_run_value(
    hive: RegistryHive,
    run_subkey: &str,
    value_name: &str,
    value_type_expand: bool,
    raw_command: &str,
    approved_subkey: Option<&str>,
    had_approved: bool,
    approved_bytes: Option<&[u8]>,
) -> Result<(), StartupOpError> {
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
            RegCloseKey, RegCreateKeyExW, RegSetValueExW,
        },
    };

    let root = hkey_from_hive(hive);
    let subkey_w = crate::paths::to_wide(run_subkey);
    let mut handle: HKEY = ptr::null_mut();
    let create_status = unsafe {
        RegCreateKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            ptr::null(),
            &mut handle,
            ptr::null_mut(),
        )
    };
    if create_status != ERROR_SUCCESS {
        return Err(map_reg_error("RegCreateKeyExW", run_subkey, create_status));
    }
    struct Guard(HKEY);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { RegCloseKey(self.0) };
            }
        }
    }
    let _guard = Guard(handle);

    let name_w = crate::paths::to_wide(value_name);
    let data_w = crate::paths::to_wide(raw_command);
    let byte_len = u32::try_from(data_w.len() * size_of::<u16>())
        .map_err(|_| StartupOpError::Other("Valor demasiado largo.".to_owned()))?;
    let reg_type = if value_type_expand {
        REG_EXPAND_SZ
    } else {
        REG_SZ
    };
    let set_status = unsafe {
        RegSetValueExW(
            handle,
            name_w.as_ptr(),
            0,
            reg_type,
            data_w.as_ptr().cast::<u8>(),
            byte_len,
        )
    };
    if set_status != ERROR_SUCCESS {
        return Err(map_reg_error("RegSetValueExW", value_name, set_status));
    }

    if let Some(sub) = approved_subkey {
        restore_startup_approved(hive, sub, value_name, had_approved, approved_bytes)?;
    }
    Ok(())
}

#[cfg(not(windows))]
#[allow(clippy::too_many_arguments)]
pub fn restore_deleted_run_value(
    _hive: RegistryHive,
    _run_subkey: &str,
    _value_name: &str,
    _value_type_expand: bool,
    _raw_command: &str,
    _approved_subkey: Option<&str>,
    _had_approved: bool,
    _approved_bytes: Option<&[u8]>,
) -> Result<(), StartupOpError> {
    Err(StartupOpError::Other(
        "Solo disponible en Windows.".to_owned(),
    ))
}

#[cfg(windows)]
fn hkey_from_hive(hive: RegistryHive) -> windows_sys::Win32::System::Registry::HKEY {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    match hive {
        RegistryHive::Hkcu => HKEY_CURRENT_USER,
        RegistryHive::Hklm => HKEY_LOCAL_MACHINE,
    }
}

#[cfg(windows)]
fn map_reg_error(op: &str, target: &str, code: u32) -> StartupOpError {
    if code == windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED {
        StartupOpError::AccessDenied(format!(
            "Acceso denegado en {target}. Reinicia CleanBoot como administrador para aplicar este cambio."
        ))
    } else {
        let err = std::io::Error::from_raw_os_error(code as i32);
        StartupOpError::Other(format!("{op}({target}) falló: {err}"))
    }
}

#[cfg(windows)]
fn read_run_values(hive: RegistryHive, subkey: &str) -> Result<Vec<(String, String)>, String> {
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND,
            ERROR_SUCCESS,
        },
        System::Registry::{
            HKEY, KEY_READ, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegEnumValueW,
            RegOpenKeyExW,
        },
    };

    let root = hkey_from_hive(hive);
    let subkey_w = crate::paths::to_wide(subkey);
    let mut handle: HKEY = ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut handle,
        )
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return Ok(Vec::new());
    }
    if status != ERROR_SUCCESS {
        let err = std::io::Error::from_raw_os_error(status as i32);
        return Err(format!(
            "No se pudo leer {}\\{subkey}: {err}",
            hive.short_name()
        ));
    }

    struct Guard(HKEY);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { RegCloseKey(self.0) };
            }
        }
    }
    let _guard = Guard(handle);

    let mut out = Vec::new();
    let mut index = 0u32;
    let mut name_cap = 512usize;
    let mut data_cap = 2048usize;

    loop {
        let mut name_buf = vec![0u16; name_cap];
        let mut name_len = name_buf.len() as u32;
        let mut value_type: u32 = 0;
        let mut data_buf = vec![0u8; data_cap];
        let mut data_len = data_buf.len() as u32;

        let res = unsafe {
            RegEnumValueW(
                handle,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null(),
                &mut value_type,
                data_buf.as_mut_ptr(),
                &mut data_len,
            )
        };
        if res == ERROR_NO_MORE_ITEMS {
            break;
        }
        if res == ERROR_MORE_DATA {
            name_cap = (name_len as usize + 1).max(name_cap * 2);
            data_cap = (data_len as usize + 2).max(data_cap * 2);
            continue;
        }
        if res != ERROR_SUCCESS {
            break;
        }
        index += 1;

        if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
            continue;
        }
        let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let byte_slice = &data_buf[..(data_len as usize).min(data_buf.len())];
        let u16s: Vec<u16> = byte_slice
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let trimmed = u16s.strip_suffix(&[0]).unwrap_or(&u16s);
        let cmd = String::from_utf16_lossy(trimmed).trim().to_owned();
        if !name.is_empty() && !cmd.is_empty() {
            out.push((name, cmd));
        }
    }
    Ok(out)
}

#[cfg(windows)]
fn read_approved_map(hive: RegistryHive, subkey: &str) -> Vec<(String, Vec<u8>)> {
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
        System::Registry::{
            HKEY, KEY_READ, KEY_WOW64_64KEY, REG_BINARY, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
        },
    };

    let root = hkey_from_hive(hive);
    let subkey_w = crate::paths::to_wide(subkey);
    let mut handle: HKEY = ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut handle,
        )
    };
    if status != ERROR_SUCCESS {
        return Vec::new();
    }

    struct Guard(HKEY);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { RegCloseKey(self.0) };
            }
        }
    }
    let _guard = Guard(handle);

    let mut out = Vec::new();
    let mut index = 0u32;
    let mut name_cap = 512usize;
    let mut data_cap = 64usize;

    loop {
        let mut name_buf = vec![0u16; name_cap];
        let mut name_len = name_buf.len() as u32;
        let mut value_type: u32 = 0;
        let mut data_buf = vec![0u8; data_cap];
        let mut data_len = data_buf.len() as u32;

        let res = unsafe {
            RegEnumValueW(
                handle,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null(),
                &mut value_type,
                data_buf.as_mut_ptr(),
                &mut data_len,
            )
        };
        if res == ERROR_NO_MORE_ITEMS {
            break;
        }
        if res == ERROR_MORE_DATA {
            name_cap = (name_len as usize + 1).max(name_cap * 2);
            data_cap = (data_len as usize).max(data_cap * 2);
            continue;
        }
        if res != ERROR_SUCCESS {
            break;
        }
        index += 1;

        if value_type == REG_BINARY {
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let bytes = data_buf[..(data_len as usize).min(data_buf.len())].to_vec();
            out.push((name, bytes));
        }
    }
    out
}

#[cfg(windows)]
fn resolve_user_startup_dir() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::FOLDERID_Startup;
    known_folder_path(&FOLDERID_Startup).or_else(|| {
        let p = expand_env_vars(r"%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup");
        (!p.contains('%')).then(|| PathBuf::from(p))
    })
}

#[cfg(windows)]
fn resolve_common_startup_dir() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::FOLDERID_CommonStartup;
    known_folder_path(&FOLDERID_CommonStartup).or_else(|| {
        let p = expand_env_vars(r"%ProgramData%\Microsoft\Windows\Start Menu\Programs\StartUp");
        (!p.contains('%')).then(|| PathBuf::from(p))
    })
}

#[cfg(windows)]
fn known_folder_path(folder_id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use windows_sys::Win32::{
        Foundation::S_OK, System::Com::CoTaskMemFree, UI::Shell::SHGetKnownFolderPath,
    };

    let mut ptr: windows_sys::core::PWSTR = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, std::ptr::null_mut(), &mut ptr) };
    if hr != S_OK || ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        let text = String::from_utf16_lossy(slice);
        CoTaskMemFree(ptr.cast());
        Some(PathBuf::from(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_startup_approved_enabled_and_disabled_blobs() {
        assert!(is_approved_enabled(None));
        assert!(is_approved_enabled(Some(&[
            0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(is_approved_enabled(Some(&[
            0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(!is_approved_enabled(Some(&[
            0x03, 0, 0, 0, 0xE2, 0xB7, 0xDC, 0x91, 0x19, 0xE4, 0xDC, 0x01
        ])));
        assert!(!is_approved_enabled(Some(&[
            0x07, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
    }

    #[test]
    fn encodes_startup_approved_preserving_timestamp_bytes() {
        let disabled = [
            0x03, 0x00, 0x00, 0x00, 0x92, 0x0F, 0x03, 0x44, 0x95, 0x89, 0xDD, 0x01,
        ];
        let re_enabled = encode_startup_approved(Some(&disabled), true);
        assert_eq!(re_enabled[0], 0x02);
        assert_eq!(&re_enabled[1..], &disabled[1..]);

        let re_disabled = encode_startup_approved(Some(&re_enabled), false);
        assert_eq!(re_disabled, disabled);

        let security_health = [
            0x06, 0x00, 0x00, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
        ];
        let sh_disabled = encode_startup_approved(Some(&security_health), false);
        assert_eq!(sh_disabled[0], 0x07);
        assert_eq!(&sh_disabled[1..], &security_health[1..]);
        let sh_enabled = encode_startup_approved(Some(&sh_disabled), true);
        assert_eq!(sh_enabled, security_health);

        let fresh_disabled = encode_startup_approved(None, false);
        assert_eq!(fresh_disabled, [0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn builds_reg_export_args_for_run_backup() {
        let args = reg_export_args(
            RegistryHive::Hkcu,
            RUN_SUBKEY,
            std::path::Path::new(r"C:\Backups\item.reg"),
        );
        assert_eq!(
            args,
            vec![
                "export",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                r"C:\Backups\item.reg",
                "/y"
            ]
        );
    }
}
