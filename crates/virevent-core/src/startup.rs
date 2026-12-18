use crate::error::{Result, VireventError};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ, REG_VALUE_TYPE,
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{PCWSTR, w};

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE_NAME: PCWSTR = w!("Virevent");
const PERSONALIZE_SUBKEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const LIGHT_THEME_VALUE: PCWSTR = w!("AppsUseLightTheme");

/// Checks whether `Virevent` is registered in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn is_autostart_enabled() -> bool {
    let mut hkey = HKEY::default();
    // SAFETY: Valid UTF-16 subkey constant and stack `HKEY`.
    let open_err =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_READ, &mut hkey) };
    if open_err != ERROR_SUCCESS {
        return false;
    }

    let mut val_type = REG_VALUE_TYPE::default();
    let mut data_len: u32 = 0;
    // SAFETY: Querying value existence and size with null buffer.
    let query_err = unsafe {
        RegQueryValueExW(
            hkey,
            RUN_VALUE_NAME,
            None,
            Some(&mut val_type),
            None,
            Some(&mut data_len),
        )
    };
    let _ = unsafe { RegCloseKey(hkey) };

    query_err == ERROR_SUCCESS && data_len > 2
}

/// Resolves the path to `virevent-tray.exe` next to the currently running binary.
pub fn resolve_tray_exe_path() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    let file_name = current.file_name()?.to_string_lossy().to_ascii_lowercase();
    if file_name == "virevent-tray.exe" {
        return Some(current);
    }
    let candidate = current.parent()?.join("virevent-tray.exe");
    if candidate.exists() {
        Some(candidate)
    } else {
        Some(current)
    }
}

/// Resolves the path to `virevent-gui.exe` next to the currently running binary.
pub fn resolve_gui_exe_path() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    let candidate = current.parent()?.join("virevent-gui.exe");
    if candidate.exists() {
        return Some(candidate);
    }
    None
}

/// Enables or disables Windows startup (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`).
pub fn set_autostart_enabled(enable: bool, explicit_tray_exe: Option<&Path>) -> Result<()> {
    let mut hkey = HKEY::default();
    // SAFETY: Valid UTF-16 subkey constant and stack `HKEY`.
    let open_err = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_err != ERROR_SUCCESS {
        return Err(VireventError::from_win32(
            "RegOpenKeyExW(HKCU\\Run)",
            open_err.0,
        ));
    }

    let result = if enable {
        let exe_path = explicit_tray_exe
            .map(Path::to_path_buf)
            .or_else(resolve_tray_exe_path)
            .ok_or(VireventError::ConfigDirUnavailable)?;
        let quoted = format!("\"{}\"", exe_path.display());
        let wide: Vec<u16> = quoted.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_slice =
            unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
        let set_err =
            unsafe { RegSetValueExW(hkey, RUN_VALUE_NAME, Some(0), REG_SZ, Some(byte_slice)) };
        if set_err != ERROR_SUCCESS {
            Err(VireventError::from_win32(
                "RegSetValueExW(HKCU\\Run)",
                set_err.0,
            ))
        } else {
            Ok(())
        }
    } else {
        let del_err = unsafe { RegDeleteValueW(hkey, RUN_VALUE_NAME) };
        // Ignore ERROR_FILE_NOT_FOUND (2) when value was already absent
        if del_err != ERROR_SUCCESS && del_err.0 != 2 {
            Err(VireventError::from_win32(
                "RegDeleteValueW(HKCU\\Run)",
                del_err.0,
            ))
        } else {
            Ok(())
        }
    };

    let _ = unsafe { RegCloseKey(hkey) };
    result
}

/// Reads Windows 10/11 `AppsUseLightTheme` (`0` = Dark mode, `1` = Light mode). Defaults to Dark (`true`).
pub fn is_system_dark_mode() -> bool {
    let mut hkey = HKEY::default();
    let open_err = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PERSONALIZE_SUBKEY,
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_err != ERROR_SUCCESS {
        return true;
    }

    let mut val: u32 = 0;
    let mut len: u32 = std::mem::size_of::<u32>() as u32;
    let mut kind = REG_VALUE_TYPE::default();
    let query_err = unsafe {
        RegQueryValueExW(
            hkey,
            LIGHT_THEME_VALUE,
            None,
            Some(&mut kind),
            Some((&mut val as *mut u32).cast::<u8>()),
            Some(&mut len),
        )
    };
    let _ = unsafe { RegCloseKey(hkey) };

    if query_err == ERROR_SUCCESS && kind == REG_DWORD {
        val == 0
    } else {
        true
    }
}
