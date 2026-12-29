//! Ícono nativo de ventana Win32, verificación de permisos UAC y apertura en el Explorador.

use std::path::Path;

use eframe::egui;

#[cfg(windows)]
use crate::paths::to_wide;

pub const APP_TITLE: &str = "CleanBoot";

/// Decodifica una entrada 32-bit BGRA DIB del ICO incrustado para entregarla a `ViewportBuilder`.
pub fn load_viewport_icon(ico_bytes: &[u8]) -> Option<egui::IconData> {
    let entries = parse_ico_entries(ico_bytes);
    for preferred in [64_u32, 48, 32] {
        if let Some(&(w, h, _, payload)) = entries
            .iter()
            .find(|&&(w, h, _, _)| w == preferred && h == preferred)
            && let Some(icon) = decode_dib_entry_rgba(w, h, payload)
        {
            return Some(icon);
        }
    }
    None
}

pub fn parse_ico_entries(ico_bytes: &[u8]) -> Vec<(u32, u32, u16, &[u8])> {
    if ico_bytes.len() < 6 {
        return Vec::new();
    }
    let kind = u16::from_le_bytes([ico_bytes[2], ico_bytes[3]]);
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
    if kind != 1 || ico_bytes.len() < 6 + count * 16 {
        return Vec::new();
    }
    (0..count)
        .filter_map(|i| {
            let entry = &ico_bytes[6 + i * 16..6 + (i + 1) * 16];
            let w = if entry[0] == 0 {
                256
            } else {
                u32::from(entry[0])
            };
            let h = if entry[1] == 0 {
                256
            } else {
                u32::from(entry[1])
            };
            let bpp = u16::from_le_bytes([entry[6], entry[7]]);
            let len = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
            let off = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
            ico_bytes
                .get(off..off.saturating_add(len))
                .map(|slice| (w, h, bpp, slice))
        })
        .collect()
}

pub fn decode_dib_entry_rgba(w: u32, h: u32, payload: &[u8]) -> Option<egui::IconData> {
    if payload.len() < 40 {
        return None;
    }
    let header_sz = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
    let bpp = u16::from_le_bytes([payload[14], payload[15]]);
    let pixel_bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if bpp != 32 || payload.len() < header_sz.checked_add(pixel_bytes)? {
        return None;
    }
    let src = &payload[header_sz..header_sz + pixel_bytes];
    let mut rgba = vec![0u8; pixel_bytes];
    let row_bytes = w as usize * 4;
    for y in 0..h as usize {
        let src_row = &src[(h as usize - 1 - y) * row_bytes..(h as usize - y) * row_bytes];
        let dst_row = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
        for (s, d) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
    }
    Some(egui::IconData {
        rgba,
        width: w,
        height: h,
    })
}

/// Aplica `WM_SETICON` y `SetClassLongPtrW` (`GCLP_HICON` / `GCLP_HICONSM`) sobre el `HWND`.
#[cfg(windows)]
pub fn ensure_window_icons(ico_bytes: &[u8]) -> bool {
    use std::sync::OnceLock;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::WindowsAndMessaging::{
            CreateIconFromResourceEx, EnumThreadWindows, GCLP_HICON, GCLP_HICONSM, GW_OWNER,
            GetSystemMetrics, GetWindow, GetWindowTextW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
            LR_DEFAULTCOLOR, LR_SHARED, LoadImageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
            SendMessageW, SetClassLongPtrW, WM_GETICON, WM_SETICON,
        },
    };

    unsafe extern "system" fn enum_main_hwnd(hwnd: HWND, lparam: LPARAM) -> i32 {
        let owner = unsafe { GetWindow(hwnd, GW_OWNER) };
        if !owner.is_null() {
            return 1;
        }
        let mut buf = [0u16; 64];
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title.starts_with(APP_TITLE) {
                let out = unsafe { &mut *(lparam as *mut HWND) };
                *out = hwnd;
                return 0;
            }
        }
        1
    }

    fn load_exe_icon(cx: i32, cy: i32) -> Option<isize> {
        const IDI_MAIN: *const u16 = std::ptr::without_provenance(1);
        let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
        if hinst.is_null() {
            return None;
        }
        let handle = unsafe { LoadImageW(hinst, IDI_MAIN, IMAGE_ICON, cx, cy, LR_SHARED) };
        (!handle.is_null()).then_some(handle as isize)
    }

    fn create_icon_from_ico(ico_bytes: &[u8], target_size: i32) -> Option<isize> {
        let entries = parse_ico_entries(ico_bytes);
        let target = target_size.max(16) as u32;
        let (_, _, _, payload) = entries
            .into_iter()
            .min_by_key(|&(w, _, _, _)| (w < target, w.abs_diff(target)))?;
        let handle = unsafe {
            CreateIconFromResourceEx(
                payload.as_ptr(),
                payload.len() as u32,
                1,
                0x0003_0000,
                target as i32,
                target as i32,
                LR_DEFAULTCOLOR,
            )
        };
        (!handle.is_null()).then_some(handle as isize)
    }

    let mut hwnd: HWND = std::ptr::null_mut();
    let tid = unsafe { GetCurrentThreadId() };
    unsafe {
        EnumThreadWindows(tid, Some(enum_main_hwnd), (&raw mut hwnd) as LPARAM);
    }
    if hwnd.is_null() {
        return false;
    }

    static CACHED_ICONS: OnceLock<(isize, isize)> = OnceLock::new();
    let &(h_big, h_small) = CACHED_ICONS.get_or_init(|| {
        let (cx_big, cy_big, cx_sm, cy_sm) = unsafe {
            (
                GetSystemMetrics(SM_CXICON).max(32),
                GetSystemMetrics(SM_CYICON).max(32),
                GetSystemMetrics(SM_CXSMICON).max(16),
                GetSystemMetrics(SM_CYSMICON).max(16),
            )
        };
        let big = load_exe_icon(cx_big, cy_big)
            .or_else(|| create_icon_from_ico(ico_bytes, cx_big))
            .unwrap_or(0);
        let small = load_exe_icon(cx_sm, cy_sm)
            .or_else(|| create_icon_from_ico(ico_bytes, cx_sm))
            .unwrap_or(0);
        (big, small)
    });

    unsafe {
        if h_big != 0 && SendMessageW(hwnd, WM_GETICON, ICON_BIG as usize, 0) != h_big {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, h_big);
            SetClassLongPtrW(hwnd, GCLP_HICON, h_big);
        }
        if h_small != 0 && SendMessageW(hwnd, WM_GETICON, ICON_SMALL as usize, 0) != h_small {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, h_small);
            SetClassLongPtrW(hwnd, GCLP_HICONSM, h_small);
        }
    }
    true
}

#[cfg(not(windows))]
pub fn ensure_window_icons(_ico_bytes: &[u8]) -> bool {
    true
}

/// Comprueba si el proceso actual tiene token elevado de Administrador.
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    let mut token: HANDLE = std::ptr::null_mut();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok == 0 || token.is_null() {
        return false;
    }

    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut returned: u32 = 0;
    let info_ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    unsafe { CloseHandle(token) };
    info_ok != 0 && elevation.TokenIsElevated != 0
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// Relanza el ejecutable actual solicitando elevación UAC mediante `ShellExecuteW` (`runas`).
#[cfg(windows)]
pub fn relaunch_as_admin() -> Result<(), String> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let exe = std::env::current_exe()
        .map_err(|err| format!("No se pudo localizar el ejecutable actual: {err}"))?;
    let exe_str = exe.to_string_lossy();
    let clean_exe = exe_str.strip_prefix(r"\\?\").unwrap_or(&exe_str);
    let verb = to_wide("runas");
    let file = to_wide(clean_exe);

    let hinst = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = hinst as isize;
    if code > 32 {
        Ok(())
    } else {
        Err("No se concedieron permisos de administrador (UAC cancelado o denegado).".to_owned())
    }
}

#[cfg(not(windows))]
pub fn relaunch_as_admin() -> Result<(), String> {
    Err("La elevación UAC solo está disponible en Windows.".to_owned())
}

/// Abre la ubicación de un archivo en el Explorador (`explorer.exe /select,"<ruta>"`).
#[cfg(windows)]
pub fn open_file_location(path_str: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let clean = path_str.trim().trim_matches('"');
    let path = Path::new(clean);
    if path.exists() {
        let arg = format!("/select,\"{clean}\"");
        Command::new("explorer.exe")
            .raw_arg(arg)
            .spawn()
            .map_err(|err| format!("No se pudo abrir el Explorador: {err}"))?;
        return Ok(());
    }
    if let Some(parent) = path.parent()
        && parent.exists()
    {
        Command::new("explorer.exe")
            .arg(parent)
            .spawn()
            .map_err(|err| format!("No se pudo abrir la carpeta contenedora: {err}"))?;
        return Ok(());
    }
    Err(format!("La ubicación no existe en disco: {clean}"))
}

#[cfg(not(windows))]
pub fn open_file_location(_path_str: &str) -> Result<(), String> {
    Err("Solo disponible en Windows.".to_owned())
}
