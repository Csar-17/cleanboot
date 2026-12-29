//! Resolución de rutas ejecutables, expansión de variables, accesos directos y metadatos PE.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::model::BinaryStatus;

const KNOWN_EXE_EXTS: &[&str] = &[
    ".exe", ".com", ".bat", ".cmd", ".vbs", ".ps1", ".msc", ".cpl", ".sys", ".lnk", ".dll",
];

#[derive(Clone, Debug, Default)]
pub struct BinaryMeta {
    pub company: Option<String>,
    pub file_description: Option<String>,
}

#[derive(Clone, Debug)]
pub struct InspectedBinary {
    pub executable_path: Option<String>,
    pub status: BinaryStatus,
    pub company: Option<String>,
    pub file_description: Option<String>,
    pub is_microsoft: bool,
}

#[derive(Default)]
pub struct VersionCache {
    entries: HashMap<String, (BinaryStatus, BinaryMeta)>,
}

impl VersionCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inspect_command(&mut self, raw_command: &str) -> InspectedBinary {
        let Some(exe_path) = extract_executable_path(raw_command) else {
            return InspectedBinary {
                executable_path: None,
                status: BinaryStatus::NotApplicable,
                company: None,
                file_description: None,
                is_microsoft: false,
            };
        };
        self.inspect_resolved_path(exe_path)
    }

    pub fn inspect_resolved_path(&mut self, exe_path: String) -> InspectedBinary {
        let key = exe_path.to_ascii_lowercase();
        let (status, meta) = if let Some(cached) = self.entries.get(&key) {
            cached.clone()
        } else {
            let status = if Path::new(&exe_path).is_file() {
                BinaryStatus::Found
            } else {
                BinaryStatus::Missing
            };
            let meta = if status == BinaryStatus::Found {
                read_file_version_info(&exe_path)
            } else {
                BinaryMeta::default()
            };
            self.entries.insert(key, (status, meta.clone()));
            (status, meta)
        };

        let is_microsoft = detect_is_microsoft(&exe_path, meta.company.as_deref());
        InspectedBinary {
            executable_path: Some(exe_path),
            status,
            company: meta.company,
            file_description: meta.file_description,
            is_microsoft,
        }
    }
}

/// Normaliza prefijos NT/UNC (`\\?\`, `\??\`, `\SystemRoot\`) antes de expandir variables.
pub fn normalize_nt_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(unc) = trimmed.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    if let Some(local) = trimmed.strip_prefix(r"\\?\") {
        return local.to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix(r"\??\") {
        return rest.to_owned();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with(r"\systemroot\") {
        return format!(r"%SystemRoot%\{}", &trimmed[r"\systemroot\".len()..]);
    }
    if lower.starts_with(r"system32\") || lower.starts_with(r"syswow64\") {
        return format!(r"%SystemRoot%\{trimmed}");
    }
    trimmed.to_owned()
}

/// Expande variables `%VAR%` usando `ExpandEnvironmentStringsW` en Windows.
pub fn expand_env_vars(input: &str) -> String {
    let normalized = normalize_nt_prefix(input);
    #[cfg(windows)]
    {
        expand_env_win32(&normalized)
    }
    #[cfg(not(windows))]
    {
        expand_env_with(&normalized, |name| std::env::var(name).ok())
    }
}

#[cfg(any(test, not(windows)))]
/// Expansión pura de `%VAR%` útil en pruebas unitarias sin tocar el entorno del proceso.
pub fn expand_env_with<'a, F>(input: &str, lookup: F) -> String
where
    F: Fn(&str) -> Option<String> + 'a,
{
    let normalized = normalize_nt_prefix(input);
    let mut out = String::with_capacity(normalized.len());
    let mut rest = normalized.as_str();
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        if let Some(end) = after_start.find('%') {
            let var_name = &after_start[..end];
            if !var_name.is_empty()
                && let Some(val) = lookup(var_name)
            {
                out.push_str(&val);
                rest = &after_start[end + 1..];
                continue;
            }
            out.push('%');
            rest = after_start;
        } else {
            out.push('%');
            rest = after_start;
            break;
        }
    }
    out.push_str(rest);
    out
}

/// Extrae la ruta del ejecutable desde un comando de Windows (con comillas, argumentos o variables).
pub fn extract_executable_path(raw_command: &str) -> Option<String> {
    extract_executable_with(
        raw_command,
        expand_env_vars,
        |p| Path::new(p).is_file(),
        search_path_win32,
    )
}

/// Núcleo determinista para extracción de ejecutables (testeable sin tocar disco ni registro).
pub fn extract_executable_with<E, F, S>(
    raw_command: &str,
    expand: E,
    exists: F,
    search_path: S,
) -> Option<String>
where
    E: Fn(&str) -> String,
    F: Fn(&str) -> bool,
    S: Fn(&str) -> Option<String>,
{
    let trimmed = raw_command.trim();
    if trimmed.is_empty() || trimmed.starts_with("COM {") {
        return None;
    }

    let candidate = if let Some(after_quote) = trimmed.strip_prefix('"') {
        let end = after_quote.find('"')?;
        let inner = after_quote[..end].trim();
        if inner.is_empty() {
            return None;
        }
        expand(inner)
    } else {
        let expanded = expand(trimmed);
        extract_unquoted_candidate(&expanded, &exists)
    };

    let candidate = normalize_nt_prefix(&candidate);
    if candidate.is_empty() {
        return None;
    }

    if !candidate.contains('\\')
        && !candidate.contains('/')
        && let Some(resolved) = search_path(&candidate)
    {
        return Some(resolved);
    }

    Some(candidate)
}

fn extract_unquoted_candidate<F>(expanded: &str, exists: &F) -> String
where
    F: Fn(&str) -> bool,
{
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if exists(trimmed) {
        return trimmed.to_owned();
    }

    let lower = trimmed.to_ascii_lowercase();
    let mut best_ext_pos: Option<usize> = None;

    for ext in KNOWN_EXE_EXTS {
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find(ext) {
            let end_idx = search_from + rel + ext.len();
            let boundary_ok = trimmed[end_idx..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || c == ',' || c == '"' || c == '\'');
            if boundary_ok {
                let prefix = trimmed[..end_idx].trim();
                if exists(prefix) {
                    return prefix.to_owned();
                }
                if best_ext_pos.is_none_or(|prev| end_idx < prev) {
                    best_ext_pos = Some(end_idx);
                }
            }
            search_from = end_idx;
        }
    }

    if let Some(end_idx) = best_ext_pos {
        return trimmed[..end_idx].trim().to_owned();
    }

    // Progresivamente probar prefijos separados por espacios cuando no hay extensión conocida.
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_whitespace() {
            let prefix = &trimmed[..idx];
            if exists(prefix) {
                return prefix.to_owned();
            }
        }
    }

    trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches(',')
        .to_owned()
}

pub fn detect_is_microsoft(exe_path: &str, company: Option<&str>) -> bool {
    if let Some(comp) = company {
        let lower = comp.to_ascii_lowercase();
        if lower.contains("microsoft") {
            return true;
        }
        if !lower.trim().is_empty() {
            return false;
        }
    }
    is_core_windows_dir(exe_path)
}

pub fn is_system32_or_syswow64(exe_path: &str) -> bool {
    let lower = exe_path.replace('/', "\\").to_ascii_lowercase();
    lower.contains(r"\windows\system32\") || lower.contains(r"\windows\syswow64\")
}

pub fn is_core_windows_dir(exe_path: &str) -> bool {
    let lower = exe_path.replace('/', "\\").to_ascii_lowercase();
    if lower.contains(r"\driverstore\") {
        return false;
    }
    lower.contains(r"\windows\system32\")
        || lower.contains(r"\windows\syswow64\")
        || lower.contains(r"\windows\winsxs\")
        || lower.contains(r"\windows\servicing\")
        || lower.ends_with(r"\windows\explorer.exe")
}

#[cfg(windows)]
fn expand_env_win32(input: &str) -> String {
    use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;

    let wide = to_wide(input);
    let needed = unsafe { ExpandEnvironmentStringsW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if needed == 0 {
        return input.to_owned();
    }
    let mut buf = vec![0u16; needed as usize];
    let written = unsafe { ExpandEnvironmentStringsW(wide.as_ptr(), buf.as_mut_ptr(), needed) };
    if written == 0 {
        return input.to_owned();
    }
    let slice = &buf[..((written as usize).min(buf.len()))];
    let trimmed = slice.strip_suffix(&[0]).unwrap_or(slice);
    String::from_utf16_lossy(trimmed)
}

#[cfg(not(windows))]
fn search_path_win32(_name: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn search_path_win32(name: &str) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::SearchPathW;

    let name_w = to_wide(name);
    let ext_w = (!name.contains('.')).then(|| to_wide(".exe"));
    let ext_ptr = ext_w.as_ref().map_or(std::ptr::null(), Vec::as_ptr);

    let needed = unsafe {
        SearchPathW(
            std::ptr::null(),
            name_w.as_ptr(),
            ext_ptr,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u16; needed as usize];
    let written = unsafe {
        SearchPathW(
            std::ptr::null(),
            name_w.as_ptr(),
            ext_ptr,
            needed,
            buf.as_mut_ptr(),
            std::ptr::null_mut(),
        )
    };
    if written == 0 || written >= needed {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..written as usize]))
}

#[cfg(not(windows))]
fn read_file_version_info(_path: &str) -> BinaryMeta {
    BinaryMeta::default()
}

#[cfg(windows)]
fn read_file_version_info(path: &str) -> BinaryMeta {
    use std::ffi::c_void;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };

    let path_w = to_wide(path);
    let mut handle: u32 = 0;
    let size = unsafe { GetFileVersionInfoSizeW(path_w.as_ptr(), &mut handle) };
    if size == 0 {
        return BinaryMeta::default();
    }
    let mut data = vec![0u8; size as usize];
    let ok = unsafe {
        GetFileVersionInfoW(path_w.as_ptr(), 0, size, data.as_mut_ptr().cast::<c_void>())
    };
    if ok == 0 {
        return BinaryMeta::default();
    }

    let mut codepages = Vec::new();
    let trans_sub = to_wide(r"\VarFileInfo\Translation");
    let mut trans_ptr: *mut c_void = std::ptr::null_mut();
    let mut trans_len: u32 = 0;
    if unsafe {
        VerQueryValueW(
            data.as_ptr().cast::<c_void>(),
            trans_sub.as_ptr(),
            &mut trans_ptr,
            &mut trans_len,
        )
    } != 0
        && !trans_ptr.is_null()
        && trans_len >= 4
    {
        let pairs = unsafe {
            std::slice::from_raw_parts(trans_ptr.cast::<[u16; 2]>(), (trans_len as usize) / 4)
        };
        for &[lang, cp] in pairs {
            codepages.push(format!("{lang:04x}{cp:04x}"));
        }
    }
    for fallback in ["040904b0", "040904e4", "0c0a04b0", "040a04b0", "000004b0"] {
        if !codepages.iter().any(|c| c.eq_ignore_ascii_case(fallback)) {
            codepages.push(fallback.to_owned());
        }
    }

    let query_key = |key: &str| -> Option<String> {
        for cp in &codepages {
            let sub = to_wide(&format!(r"\StringFileInfo\{cp}\{key}"));
            let mut val_ptr: *mut c_void = std::ptr::null_mut();
            let mut val_len: u32 = 0;
            if unsafe {
                VerQueryValueW(
                    data.as_ptr().cast::<c_void>(),
                    sub.as_ptr(),
                    &mut val_ptr,
                    &mut val_len,
                )
            } != 0
                && !val_ptr.is_null()
                && val_len > 0
            {
                let slice =
                    unsafe { std::slice::from_raw_parts(val_ptr.cast::<u16>(), val_len as usize) };
                let text = String::from_utf16_lossy(slice)
                    .trim_matches(['\0', ' ', '\t', '\r', '\n'])
                    .to_owned();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
        None
    };

    BinaryMeta {
        company: query_key("CompanyName"),
        file_description: query_key("FileDescription"),
    }
}

/// Resuelve el destino de un acceso directo `.lnk` mediante COM (`IShellLinkW` + `IPersistFile`).
#[cfg(windows)]
pub fn resolve_shortcut(lnk_path: &Path) -> Option<(PathBuf, String)> {
    use std::ffi::c_void;
    use windows_sys::Win32::{
        Foundation::{MAX_PATH, S_FALSE, S_OK},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            CoCreateInstance, CoInitializeEx, CoUninitialize, STGM_READ,
        },
    };
    use windows_sys::core::{GUID, HRESULT, PCWSTR, PWSTR};

    const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const IID_ISHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IID_IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

    #[repr(C)]
    struct IShellLinkWVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        _add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_path: unsafe extern "system" fn(*mut c_void, PWSTR, i32, *mut c_void, u32) -> HRESULT,
        _pad4: [*const c_void; 6],
        get_arguments: unsafe extern "system" fn(*mut c_void, PWSTR, i32) -> HRESULT,
    }

    #[repr(C)]
    struct IPersistFileVtbl {
        _query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        _add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        _get_class_id: *const c_void,
        _is_dirty: *const c_void,
        load: unsafe extern "system" fn(*mut c_void, PCWSTR, u32) -> HRESULT,
    }

    struct ComInit(bool);
    impl Drop for ComInit {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr_init = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    let _guard = ComInit(hr_init == S_OK || hr_init == S_FALSE);

    let mut shell_link: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_SHELL_LINK,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut shell_link,
        )
    };
    if hr < 0 || shell_link.is_null() {
        return None;
    }

    struct ComPtr(*mut c_void, unsafe extern "system" fn(*mut c_void) -> u32);
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { (self.1)(self.0) };
            }
        }
    }

    let sl_vtbl = unsafe { &*(*(shell_link as *const *const IShellLinkWVtbl)) };
    let _sl_guard = ComPtr(shell_link, sl_vtbl.release);

    let mut persist_file: *mut c_void = std::ptr::null_mut();
    let hr_qi =
        unsafe { (sl_vtbl.query_interface)(shell_link, &IID_IPERSIST_FILE, &mut persist_file) };
    if hr_qi < 0 || persist_file.is_null() {
        return None;
    }
    let pf_vtbl = unsafe { &*(*(persist_file as *const *const IPersistFileVtbl)) };
    let _pf_guard = ComPtr(persist_file, pf_vtbl.release);

    let lnk_w = to_wide(&lnk_path.to_string_lossy());
    let hr_load = unsafe { (pf_vtbl.load)(persist_file, lnk_w.as_ptr(), STGM_READ) };
    if hr_load < 0 {
        return None;
    }

    let mut path_buf = vec![0u16; MAX_PATH as usize * 4];
    let mut hr_path = unsafe {
        (sl_vtbl.get_path)(
            shell_link,
            path_buf.as_mut_ptr(),
            path_buf.len() as i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if hr_path < 0 || path_buf[0] == 0 {
        // Reintentar con SLGP_RAWPATH (4) si la ruta depende de variables de entorno.
        hr_path = unsafe {
            (sl_vtbl.get_path)(
                shell_link,
                path_buf.as_mut_ptr(),
                path_buf.len() as i32,
                std::ptr::null_mut(),
                4,
            )
        };
    }
    if hr_path < 0 || path_buf[0] == 0 {
        return None;
    }
    let path_len = path_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(path_buf.len());
    let raw_target = String::from_utf16_lossy(&path_buf[..path_len]);
    let expanded_target = expand_env_vars(&raw_target);

    let mut args_buf = vec![0u16; 1024];
    let hr_args = unsafe {
        (sl_vtbl.get_arguments)(shell_link, args_buf.as_mut_ptr(), args_buf.len() as i32)
    };
    let args = if hr_args >= 0 && args_buf[0] != 0 {
        let len = args_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(args_buf.len());
        String::from_utf16_lossy(&args_buf[..len]).trim().to_owned()
    } else {
        String::new()
    };

    Some((PathBuf::from(expanded_target), args))
}

#[cfg(not(windows))]
pub fn resolve_shortcut(_lnk_path: &Path) -> Option<(PathBuf, String)> {
    None
}

pub fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_env(input: &str) -> String {
        expand_env_with(input, |var| match var.to_ascii_lowercase().as_str() {
            "systemroot" | "windir" => Some(r"C:\Windows".to_owned()),
            "programfiles" => Some(r"C:\Program Files".to_owned()),
            "programfiles(x86)" => Some(r"C:\Program Files (x86)".to_owned()),
            "localappdata" => Some(r"C:\Users\Test\AppData\Local".to_owned()),
            "appdata" => Some(r"C:\Users\Test\AppData\Roaming".to_owned()),
            _ => None,
        })
    }

    #[test]
    fn extracts_quoted_executable_with_arguments_and_env_vars() {
        let cmd = r#""%ProgramFiles%\Mi App\launcher.exe" --minimized /tray "arg con espacio""#;
        let out = extract_executable_with(cmd, mock_env, |_| false, |_| None);
        assert_eq!(
            out.as_deref(),
            Some(r"C:\Program Files\Mi App\launcher.exe")
        );
    }

    #[test]
    fn extracts_unquoted_executable_with_spaces_and_arguments() {
        let cmd = r"C:\Program Files (x86)\Vendor\Service Agent.exe -k run --silent";
        let out = extract_executable_with(cmd, mock_env, |_| false, |_| None);
        assert_eq!(
            out.as_deref(),
            Some(r"C:\Program Files (x86)\Vendor\Service Agent.exe")
        );
    }

    #[test]
    fn expands_nt_systemroot_and_localappdata() {
        let cmd = r"\SystemRoot\System32\svchost.exe -k netsvcs";
        let out = extract_executable_with(
            cmd,
            mock_env,
            |p| p.eq_ignore_ascii_case(r"C:\Windows\System32\svchost.exe"),
            |_| None,
        );
        assert_eq!(out.as_deref(), Some(r"C:\Windows\System32\svchost.exe"));

        let user_cmd = r"%LOCALAPPDATA%\Programs\Tool\tool.exe --bg";
        let user_out = extract_executable_with(user_cmd, mock_env, |_| false, |_| None);
        assert_eq!(
            user_out.as_deref(),
            Some(r"C:\Users\Test\AppData\Local\Programs\Tool\tool.exe")
        );

        let roaming_cmd = r#""%APPDATA%\Mi Suite\daemon.exe" /autorun"#;
        let roaming_out = extract_executable_with(roaming_cmd, mock_env, |_| false, |_| None);
        assert_eq!(
            roaming_out.as_deref(),
            Some(r"C:\Users\Test\AppData\Roaming\Mi Suite\daemon.exe")
        );

        let nt_prefix_cmd = r"\??\C:\Windows\System32\drivers\etc.exe";
        let nt_out = extract_executable_with(
            nt_prefix_cmd,
            mock_env,
            |p| p.eq_ignore_ascii_case(r"C:\Windows\System32\drivers\etc.exe"),
            |_| None,
        );
        assert_eq!(
            nt_out.as_deref(),
            Some(r"C:\Windows\System32\drivers\etc.exe")
        );
    }

    #[test]
    fn resolves_bare_command_via_search_path() {
        let out = extract_executable_with(
            "cmd.exe /c echo ok",
            mock_env,
            |_| false,
            |name| (name == "cmd.exe").then(|| r"C:\Windows\System32\cmd.exe".to_owned()),
        );
        assert_eq!(out.as_deref(), Some(r"C:\Windows\System32\cmd.exe"));
    }

    #[test]
    fn ignores_com_handler_placeholder() {
        assert_eq!(
            extract_executable_with(
                "COM {613FBA38-A3DF-4AB8-9674-5604984A299A}",
                mock_env,
                |_| false,
                |_| None
            ),
            None
        );
    }

    #[test]
    fn distinguishes_driverstore_third_party_from_microsoft() {
        assert!(!detect_is_microsoft(
            r"C:\Windows\System32\DriverStore\FileRepository\realtek\RtkAudUService64.exe",
            Some("Realtek Semiconductor Corp.")
        ));
        assert!(detect_is_microsoft(
            r"C:\Windows\System32\svchost.exe",
            Some("Microsoft Corporation")
        ));
        assert!(detect_is_microsoft(r"C:\Windows\System32\lsass.exe", None));
    }
}
