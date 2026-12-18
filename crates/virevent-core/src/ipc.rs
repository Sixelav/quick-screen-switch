use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, PostMessageW, SW_RESTORE, SetForegroundWindow, ShowWindow, WM_APP,
};
use windows::core::{PCWSTR, w};

/// Window class name used by `virevent-tray.exe`'s hidden message-only window.
pub const TRAY_MESSAGE_WINDOW_CLASS: PCWSTR = w!("VireventTrayMessageWindow");

/// Custom Win32 message instructing `virevent-tray.exe` to reload `config.toml` (presets, hotkeys, language).
pub const WM_VIREVENT_RELOAD_CONFIG: u32 = WM_APP + 1;

/// Custom Win32 message instructing `virevent-tray.exe` to spawn or focus `virevent-gui.exe`.
pub const WM_VIREVENT_OPEN_EDITOR: u32 = WM_APP + 2;

/// Notifies a running `virevent-tray.exe` instance (if any) that `config.toml` has changed.
pub fn notify_tray_reload() {
    // SAFETY: `FindWindowW` and `PostMessageW` are safe Win32 user32 calls.
    unsafe {
        if let Ok(hwnd) = FindWindowW(TRAY_MESSAGE_WINDOW_CLASS, PCWSTR::null())
            && !hwnd.is_invalid()
        {
            let _ = PostMessageW(Some(hwnd), WM_VIREVENT_RELOAD_CONFIG, WPARAM(0), LPARAM(0));
        }
    }
}

/// Brings an already-running `virevent-gui.exe` window (matched by title `"Virevent"`) to the foreground.
pub fn focus_existing_gui_window() -> bool {
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), w!("Virevent"))
            && !hwnd.is_invalid()
        {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
            return true;
        }
    }
    false
}

/// RAII guard for a named Win32 single-instance mutex (`Local\VireventTray` or `Local\VireventGui`).
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Attempts to acquire a named mutex. Returns `None` if another instance already holds it.
    pub fn try_acquire(mutex_name: &str) -> Option<Self> {
        let wide: Vec<u16> = mutex_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is null-terminated UTF-16.
        unsafe {
            let handle = CreateMutexW(None, false, PCWSTR(wide.as_ptr())).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                return None;
            }
            Some(Self { handle })
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}
