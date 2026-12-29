//! Enumeración nativa mediante Win32 SCM, protección de servicios esenciales y cambio de inicio.

use crate::{
    model::{RiskLevel, ServiceItem, ServiceRunState, ServiceStartMode},
    paths::{VersionCache, is_system32_or_syswow64},
};

/// Lista explícita (insensible a mayúsculas) de servicios esenciales del núcleo de Windows.
const CRITICAL_PROTECTED_SERVICES: &[&str] = &[
    "rpcss",
    "dcomlaunch",
    "rpceptmapper",
    "eventlog",
    "schedule",
    "bfe",
    "mpssvc",
    "windefend",
    "wdnissvc",
    "wdnisdrv",
    "sense",
    "securityhealthservice",
    "wscsvc",
    "cryptsvc",
    "plugplay",
    "power",
    "dhcp",
    "dnscache",
    "nsi",
    "themes",
    "audiosrv",
    "audioendpointbuilder",
    "samss",
    "lsm",
    "profsvc",
    "winmgmt",
    "trustedinstaller",
    "brokerinfrastructure",
    "systemeventsbroker",
    "coremessagingregistrar",
    "usermanager",
    "gpsvc",
    "keyiso",
    "appinfo",
    "staterepository",
    "tokenbroker",
    "deviceassociationservice",
    "vaultsvc",
];

const CRITICAL_CORE_BINARIES: &[&str] = &[
    "lsass.exe",
    "services.exe",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "dwm.exe",
    "msmpeng.exe",
    "nissrv.exe",
    "securityhealthservice.exe",
    "vds.exe",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceOpError {
    Protected(String),
    AccessDenied(String),
    Other(String),
}

/// Comprueba si un servicio está protegido contra deshabilitación (lista esencial o binario crítico en System32/SysWOW64).
pub fn protection_reason(
    service_name: &str,
    binary_path: Option<&str>,
    company: Option<&str>,
    start_mode: ServiceStartMode,
) -> Option<&'static str> {
    let normalized = service_name.trim().to_ascii_lowercase();
    if CRITICAL_PROTECTED_SERVICES
        .iter()
        .any(|&name| name == normalized)
    {
        return Some("Servicio esencial protegido de Windows");
    }

    if matches!(
        start_mode,
        ServiceStartMode::Boot | ServiceStartMode::System
    ) {
        return Some("Servicio de arranque o núcleo del sistema");
    }

    if let Some(path) = binary_path
        && is_system32_or_syswow64(path)
        && company.is_some_and(|c| c.to_ascii_lowercase().contains("microsoft"))
    {
        let file_name = path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if CRITICAL_CORE_BINARIES.iter().any(|&exe| exe == file_name) {
            return Some("Binario crítico de Microsoft en System32/SysWOW64");
        }
    }

    None
}

#[cfg(test)]
pub fn is_protected_service(
    service_name: &str,
    binary_path: Option<&str>,
    company: Option<&str>,
) -> bool {
    protection_reason(service_name, binary_path, company, ServiceStartMode::Manual).is_some()
}

pub fn scan_services(cache: &mut VersionCache) -> (Vec<ServiceItem>, Option<String>) {
    #[cfg(not(windows))]
    {
        let _ = cache;
        (Vec::new(), Some("Solo disponible en Windows.".to_owned()))
    }

    #[cfg(windows)]
    {
        scan_services_win32(cache)
    }
}

#[cfg(windows)]
fn scan_services_win32(cache: &mut VersionCache) -> (Vec<ServiceItem>, Option<String>) {
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA},
        System::Services::{
            CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW,
            OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
            SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START,
            SERVICE_BOOT_START, SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_PAUSED,
            SERVICE_QUERY_CONFIG, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATE_ALL,
            SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_SYSTEM_START, SERVICE_WIN32,
        },
    };

    struct ScGuard(SC_HANDLE);
    impl Drop for ScGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CloseServiceHandle(self.0) };
            }
        }
    }

    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_ENUMERATE_SERVICE) };
    if scm.is_null() {
        let err = std::io::Error::last_os_error();
        return (
            Vec::new(),
            Some(format!("No se pudo abrir Service Control Manager: {err}")),
        );
    }
    let _scm_guard = ScGuard(scm);

    let mut bytes_needed: u32 = 0;
    let mut services_returned: u32 = 0;
    let mut resume_handle: u32 = 0;
    let mut raw_buf: Vec<u64> = Vec::new();

    loop {
        let buf_bytes = raw_buf.len() * size_of::<u64>();
        let ok = unsafe {
            EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                if raw_buf.is_empty() {
                    ptr::null_mut()
                } else {
                    raw_buf.as_mut_ptr().cast::<u8>()
                },
                buf_bytes as u32,
                &mut bytes_needed,
                &mut services_returned,
                &mut resume_handle,
                ptr::null(),
            )
        };
        if ok != 0 {
            break;
        }
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
        if code == ERROR_MORE_DATA || code == ERROR_INSUFFICIENT_BUFFER {
            let needed_words = (bytes_needed as usize).div_ceil(size_of::<u64>()).max(1);
            raw_buf.resize(needed_words, 0);
            resume_handle = 0;
            continue;
        }
        let err = std::io::Error::from_raw_os_error(code as i32);
        return (
            Vec::new(),
            Some(format!("EnumServicesStatusExW falló: {err}")),
        );
    }

    let entries = unsafe {
        std::slice::from_raw_parts(
            raw_buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
            services_returned as usize,
        )
    };

    let mut items = Vec::with_capacity(entries.len());
    for entry in entries {
        let service_name = unsafe { read_pwstr(entry.lpServiceName) };
        if service_name.is_empty() {
            continue;
        }
        let display_name = {
            let dn = unsafe { read_pwstr(entry.lpDisplayName) };
            if dn.is_empty() {
                service_name.clone()
            } else {
                dn
            }
        };

        let run_state = match entry.ServiceStatusProcess.dwCurrentState {
            SERVICE_RUNNING => ServiceRunState::Running,
            SERVICE_STOPPED => ServiceRunState::Stopped,
            SERVICE_START_PENDING => ServiceRunState::StartPending,
            SERVICE_STOP_PENDING => ServiceRunState::StopPending,
            SERVICE_PAUSED => ServiceRunState::Paused,
            other => ServiceRunState::Other(other),
        };

        let mut start_mode = ServiceStartMode::Unknown(0);
        let mut raw_command = String::new();
        let mut account = None;
        let mut description = None;
        let mut access_restricted = false;

        let svc_w = crate::paths::to_wide(&service_name);
        let svc_handle = unsafe { OpenServiceW(scm, svc_w.as_ptr(), SERVICE_QUERY_CONFIG) };
        if svc_handle.is_null() {
            let err_code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if err_code == ERROR_ACCESS_DENIED {
                access_restricted = true;
            }
        } else {
            let _svc_guard = ScGuard(svc_handle);

            let mut cfg_needed: u32 = 0;
            unsafe {
                QueryServiceConfigW(svc_handle, ptr::null_mut(), 0, &mut cfg_needed);
            }
            if cfg_needed > 0 {
                let mut cfg_buf = vec![0u64; (cfg_needed as usize).div_ceil(size_of::<u64>())];
                let ok_cfg = unsafe {
                    QueryServiceConfigW(
                        svc_handle,
                        cfg_buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>(),
                        cfg_needed,
                        &mut cfg_needed,
                    )
                };
                if ok_cfg != 0 {
                    let cfg = unsafe { &*(cfg_buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()) };
                    raw_command = unsafe { read_pwstr(cfg.lpBinaryPathName) };
                    let acct = unsafe { read_pwstr(cfg.lpServiceStartName) };
                    if !acct.is_empty() {
                        account = Some(acct);
                    }
                    start_mode = match cfg.dwStartType {
                        SERVICE_AUTO_START => {
                            if query_delayed_autostart(svc_handle) {
                                ServiceStartMode::AutomaticDelayed
                            } else {
                                ServiceStartMode::Automatic
                            }
                        }
                        SERVICE_DEMAND_START => ServiceStartMode::Manual,
                        SERVICE_DISABLED => ServiceStartMode::Disabled,
                        SERVICE_BOOT_START => ServiceStartMode::Boot,
                        SERVICE_SYSTEM_START => ServiceStartMode::System,
                        other => ServiceStartMode::Unknown(other),
                    };
                }
            }

            description = query_service_description(svc_handle);
        }

        let inspected = cache.inspect_command(&raw_command);
        let mut protect_reason = protection_reason(
            &service_name,
            inspected.executable_path.as_deref(),
            inspected.company.as_deref(),
            start_mode,
        );
        if protect_reason.is_none() && access_restricted {
            protect_reason = Some("Servicio protegido por el sistema (acceso restringido)");
        }
        let protected = protect_reason.is_some();
        let is_microsoft = inspected.is_microsoft || protected;
        let risk = if protected {
            RiskLevel::Protected
        } else if is_microsoft {
            RiskLevel::High
        } else {
            RiskLevel::Medium
        };

        items.push(ServiceItem {
            id: format!("service:{service_name}"),
            service_name,
            display_name,
            description,
            run_state,
            start_mode,
            raw_command,
            executable_path: inspected.executable_path,
            binary_status: inspected.status,
            company: inspected.company,
            file_description: inspected.file_description,
            account,
            is_microsoft,
            protected,
            protection_reason: protect_reason.map(str::to_owned),
            requires_admin: true,
            risk,
        });
    }

    items.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
            .then_with(|| a.service_name.cmp(&b.service_name))
    });
    (items, None)
}

#[cfg(windows)]
fn query_delayed_autostart(svc: windows_sys::Win32::System::Services::SC_HANDLE) -> bool {
    use windows_sys::Win32::System::Services::{
        QueryServiceConfig2W, SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
        SERVICE_DELAYED_AUTO_START_INFO,
    };

    let mut info = SERVICE_DELAYED_AUTO_START_INFO {
        fDelayedAutostart: 0,
    };
    let mut needed = 0u32;
    let ok = unsafe {
        QueryServiceConfig2W(
            svc,
            SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
            (&raw mut info).cast::<u8>(),
            size_of::<SERVICE_DELAYED_AUTO_START_INFO>() as u32,
            &mut needed,
        )
    };
    ok != 0 && info.fDelayedAutostart != 0
}

#[cfg(windows)]
fn query_service_description(
    svc: windows_sys::Win32::System::Services::SC_HANDLE,
) -> Option<String> {
    use windows_sys::Win32::System::Services::{
        QueryServiceConfig2W, SERVICE_CONFIG_DESCRIPTION, SERVICE_DESCRIPTIONW,
    };

    let mut needed = 0u32;
    unsafe {
        QueryServiceConfig2W(
            svc,
            SERVICE_CONFIG_DESCRIPTION,
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
    }
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
    let ok = unsafe {
        QueryServiceConfig2W(
            svc,
            SERVICE_CONFIG_DESCRIPTION,
            buf.as_mut_ptr().cast::<u8>(),
            needed,
            &mut needed,
        )
    };
    if ok == 0 {
        return None;
    }
    let desc = unsafe { &*(buf.as_ptr().cast::<SERVICE_DESCRIPTIONW>()) };
    let text = unsafe { read_pwstr(desc.lpDescription) };
    (!text.trim().is_empty()).then_some(text)
}

#[cfg(windows)]
unsafe fn read_pwstr(ptr: windows_sys::core::PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

pub fn service_registry_key(service_name: &str) -> String {
    format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{service_name}")
}

pub fn service_reg_export_args(service_name: &str, dest_reg: &std::path::Path) -> Vec<String> {
    vec![
        "export".to_owned(),
        service_registry_key(service_name),
        dest_reg.to_string_lossy().into_owned(),
        "/y".to_owned(),
    ]
}

pub fn service_reg_import_args(reg_file: &std::path::Path) -> Vec<String> {
    vec!["import".to_owned(), reg_file.to_string_lossy().into_owned()]
}

/// Exporta la clave `HKLM\SYSTEM\CurrentControlSet\Services\<nombre>` a un `.reg` antes de borrar el servicio.
pub fn export_service_registry(
    service_name: &str,
    dest_reg: &std::path::Path,
) -> Result<(), ServiceOpError> {
    #[cfg(not(windows))]
    {
        let _ = (service_name, dest_reg);
        Err(ServiceOpError::Other(
            "Solo disponible en Windows.".to_owned(),
        ))
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Some(parent) = dest_reg.parent() {
            std::fs::create_dir_all(parent).map_err(|err| {
                ServiceOpError::Other(format!("No se pudo crear carpeta de respaldos: {err}"))
            })?;
        }
        let args = service_reg_export_args(service_name, dest_reg);
        let output = Command::new("reg.exe")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|err| {
                ServiceOpError::Other(format!("No se pudo ejecutar reg.exe export: {err}"))
            })?;
        if !output.status.success() || !dest_reg.is_file() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(ServiceOpError::Other(format!(
                "No se pudo exportar la clave del servicio {service_name}; borrado abortado. {} {}",
                stderr.trim(),
                stdout.trim()
            )));
        }
        Ok(())
    }
}

/// Elimina un servicio no protegido y detenido mediante Win32 `DeleteService`.
pub fn delete_service(
    service_name: &str,
    run_state: ServiceRunState,
    binary_path: Option<&str>,
    company: Option<&str>,
    start_mode: ServiceStartMode,
) -> Result<(), ServiceOpError> {
    if let Some(reason) = protection_reason(service_name, binary_path, company, start_mode) {
        return Err(ServiceOpError::Protected(format!(
            "Acción bloqueada: {service_name} ({reason})."
        )));
    }
    if run_state != ServiceRunState::Stopped {
        return Err(ServiceOpError::Other(format!(
            "El servicio {service_name} sigue en estado '{}'. Detenlo o deshabilítalo antes de eliminarlo.",
            run_state.label()
        )));
    }

    #[cfg(not(windows))]
    {
        Err(ServiceOpError::Other(
            "Solo disponible en Windows.".to_owned(),
        ))
    }

    #[cfg(windows)]
    {
        use std::ptr;
        use windows_sys::Win32::{
            Foundation::ERROR_ACCESS_DENIED,
            Storage::FileSystem::DELETE,
            System::Services::{
                CloseServiceHandle, DeleteService, OpenSCManagerW, OpenServiceW, SC_HANDLE,
                SC_MANAGER_CONNECT,
            },
        };

        struct ScGuard(SC_HANDLE);
        impl Drop for ScGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe { CloseServiceHandle(self.0) };
                }
            }
        }

        let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
        if scm.is_null() {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code == ERROR_ACCESS_DENIED {
                return Err(ServiceOpError::AccessDenied(
                    "Acceso denegado en SCM. Reinicia CleanBoot como administrador para eliminar servicios."
                        .to_owned(),
                ));
            }
            return Err(ServiceOpError::Other(format!(
                "OpenSCManagerW falló: {}",
                std::io::Error::from_raw_os_error(code as i32)
            )));
        }
        let _scm_guard = ScGuard(scm);

        let svc_w = crate::paths::to_wide(service_name);
        let svc = unsafe { OpenServiceW(scm, svc_w.as_ptr(), DELETE) };
        if svc.is_null() {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code == ERROR_ACCESS_DENIED {
                return Err(ServiceOpError::AccessDenied(format!(
                    "Acceso denegado al eliminar el servicio {service_name}. Reinicia CleanBoot como administrador."
                )));
            }
            return Err(ServiceOpError::Other(format!(
                "OpenServiceW({service_name}, DELETE) falló: {}",
                std::io::Error::from_raw_os_error(code as i32)
            )));
        }
        let _svc_guard = ScGuard(svc);

        let ok = unsafe { DeleteService(svc) };
        if ok == 0 {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code == ERROR_ACCESS_DENIED {
                return Err(ServiceOpError::AccessDenied(format!(
                    "Acceso denegado al llamar DeleteService para {service_name}."
                )));
            }
            return Err(ServiceOpError::Other(format!(
                "DeleteService({service_name}) falló: {}",
                std::io::Error::from_raw_os_error(code as i32)
            )));
        }
        Ok(())
    }
}

/// Restaura un servicio eliminado importando su archivo `.reg` guardado.
pub fn restore_service_from_reg(reg_file: &std::path::Path) -> Result<(), ServiceOpError> {
    if !reg_file.is_file() {
        return Err(ServiceOpError::Other(format!(
            "No se encuentra el archivo de respaldo .reg: {}",
            reg_file.display()
        )));
    }

    #[cfg(not(windows))]
    {
        Err(ServiceOpError::Other(
            "Solo disponible en Windows.".to_owned(),
        ))
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let args = service_reg_import_args(reg_file);
        let output = Command::new("reg.exe")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|err| {
                ServiceOpError::Other(format!("No se pudo ejecutar reg.exe import: {err}"))
            })?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let combined = format!("{stderr} {stdout}").trim().to_owned();
        let lower = combined.to_ascii_lowercase();
        if lower.contains("acceso denegado") || lower.contains("access is denied") {
            return Err(ServiceOpError::AccessDenied(
                "Acceso denegado al importar la clave de servicio en HKLM. Reinicia CleanBoot como administrador."
                    .to_owned(),
            ));
        }
        Err(ServiceOpError::Other(if combined.is_empty() {
            "reg.exe import devolvió error.".to_owned()
        } else {
            combined
        }))
    }
}

/// Cambia el tipo de inicio de un servicio no protegido mediante `ChangeServiceConfigW`.
pub fn set_service_start_mode(
    service_name: &str,
    target_mode: ServiceStartMode,
    binary_path: Option<&str>,
    company: Option<&str>,
) -> Result<(), ServiceOpError> {
    if let Some(reason) = protection_reason(service_name, binary_path, company, target_mode) {
        return Err(ServiceOpError::Protected(format!(
            "Acción bloqueada: {service_name} ({reason})."
        )));
    }

    #[cfg(not(windows))]
    {
        let _ = target_mode;
        Err(ServiceOpError::Other(
            "Solo disponible en Windows.".to_owned(),
        ))
    }

    #[cfg(windows)]
    {
        use std::ptr;
        use windows_sys::Win32::{
            Foundation::ERROR_ACCESS_DENIED,
            System::Services::{
                ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, OpenSCManagerW,
                OpenServiceW, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_AUTO_START,
                SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DEMAND_START, SERVICE_DISABLED,
                SERVICE_NO_CHANGE,
            },
        };

        struct ScGuard(SC_HANDLE);
        impl Drop for ScGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe { CloseServiceHandle(self.0) };
                }
            }
        }

        let (win32_start, delayed_flag) = match target_mode {
            ServiceStartMode::Automatic => (SERVICE_AUTO_START, Some(0)),
            ServiceStartMode::AutomaticDelayed => (SERVICE_AUTO_START, Some(1)),
            ServiceStartMode::Manual => (SERVICE_DEMAND_START, None),
            ServiceStartMode::Disabled => (SERVICE_DISABLED, None),
            _ => {
                return Err(ServiceOpError::Other(
                    "Modo de inicio no modificable desde CleanBoot.".to_owned(),
                ));
            }
        };

        let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
        if scm.is_null() {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code == ERROR_ACCESS_DENIED {
                return Err(ServiceOpError::AccessDenied(
                    "Acceso denegado en SCM. Reinicia CleanBoot como administrador.".to_owned(),
                ));
            }
            return Err(ServiceOpError::Other(format!(
                "OpenSCManagerW falló: {}",
                std::io::Error::from_raw_os_error(code as i32)
            )));
        }
        let _scm_guard = ScGuard(scm);

        let svc_w = crate::paths::to_wide(service_name);
        let svc = unsafe { OpenServiceW(scm, svc_w.as_ptr(), SERVICE_CHANGE_CONFIG) };
        if svc.is_null() {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code == ERROR_ACCESS_DENIED {
                return Err(ServiceOpError::AccessDenied(format!(
                    "Acceso denegado al modificar el servicio {service_name}. Reinicia como administrador."
                )));
            }
            return Err(ServiceOpError::Other(format!(
                "OpenServiceW({service_name}) falló: {}",
                std::io::Error::from_raw_os_error(code as i32)
            )));
        }
        let _svc_guard = ScGuard(svc);

        let ok = unsafe {
            ChangeServiceConfigW(
                svc,
                SERVICE_NO_CHANGE,
                win32_start,
                SERVICE_NO_CHANGE,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
            )
        };
        if ok == 0 {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code == ERROR_ACCESS_DENIED {
                return Err(ServiceOpError::AccessDenied(format!(
                    "Acceso denegado en ChangeServiceConfigW para {service_name}."
                )));
            }
            return Err(ServiceOpError::Other(format!(
                "ChangeServiceConfigW({service_name}) falló: {}",
                std::io::Error::from_raw_os_error(code as i32)
            )));
        }

        if let Some(delayed) = delayed_flag {
            let info = SERVICE_DELAYED_AUTO_START_INFO {
                fDelayedAutostart: delayed,
            };
            let _ = unsafe {
                ChangeServiceConfig2W(
                    svc,
                    SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                    (&raw const info).cast(),
                )
            };
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_essential_windows_services_case_insensitively() {
        for name in [
            "RpcSs",
            "rpcss",
            "DCOMLAUNCH",
            "EventLog",
            "Schedule",
            "BFE",
            "MpsSvc",
            "mpssvc",
            "WinDefend",
            "CryptSvc",
            "PlugPlay",
            "Power",
            "Dhcp",
            "Dnscache",
            "Themes",
            "AudioSrv",
            "SamSs",
            "LSM",
            "ProfSvc",
            "Winmgmt",
        ] {
            assert!(
                is_protected_service(name, None, None),
                "El servicio esencial {name} debe estar protegido"
            );
        }
    }

    #[test]
    fn protects_core_microsoft_binaries_in_system32_and_allows_third_party() {
        assert!(is_protected_service(
            "CustomCore",
            Some(r"C:\Windows\System32\lsass.exe"),
            Some("Microsoft Corporation")
        ));
        assert!(is_protected_service(
            "CustomSysWow",
            Some(r"C:\Windows\SysWOW64\wininit.exe"),
            Some("Microsoft Corporation")
        ));
        assert!(!is_protected_service(
            "ThirdPartyUpdater",
            Some(r"C:\Program Files\Acme\updater.exe"),
            Some("Acme Software")
        ));
        assert!(!is_protected_service(
            "Spooler",
            Some(r"C:\Windows\System32\spoolsv.exe"),
            Some("Microsoft Corporation")
        ));
    }

    #[test]
    fn builds_service_reg_backup_and_restore_commands() {
        let reg_path = std::path::Path::new(r"C:\Backups\svc.reg");
        assert_eq!(
            service_reg_export_args("MiServicio", reg_path),
            vec![
                "export",
                r"HKLM\SYSTEM\CurrentControlSet\Services\MiServicio",
                r"C:\Backups\svc.reg",
                "/y"
            ]
        );
        assert_eq!(
            service_reg_import_args(reg_path),
            vec!["import", r"C:\Backups\svc.reg"]
        );
    }
}
