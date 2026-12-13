#![cfg_attr(not(test), windows_subsystem = "windows")]

mod icon;
mod popup;

use qss_core::{
    AppConfig, HotkeySpec, MonitorId, PrimaryScreenBounds, SingleInstanceGuard,
    TRAY_MESSAGE_WINDOW_CLASS, WM_QSS_OPEN_EDITOR, WM_QSS_RELOAD_CONFIG, capture_display_snapshot,
    list_topology, notify_tray_reload, preset_cycle, show_undo_safety_pill,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::size_of;
use std::str::FromStr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetMessageW, HICON, IDI_APPLICATION, LoadIconW, MSG, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE,
    WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    WM_RBUTTONUP, WNDCLASSW,
};
use windows::core::w;

const WM_TRAYICON: u32 = WM_APP + 10;
const TRAY_ICON_UID: u32 = 1;
const CYCLE_HOTKEY_ID: i32 = 9_999;

#[derive(Debug, Clone)]
enum HotkeyAction {
    Preset(String),
    CycleFavorites,
}

struct TrayDaemonState {
    hwnd: HWND,
    hicon: HICON,
    owns_icon: bool,
    taskbar_created_msg: u32,
    cfg: AppConfig,
    registered_hotkeys: HashMap<i32, HotkeyAction>,
}

thread_local! {
    static DAEMON: RefCell<Option<TrayDaemonState>> = const { RefCell::new(None) };
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let Some(_instance_guard) = SingleInstanceGuard::try_acquire("Local\\QuickScreenSwitchTray")
    else {
        notify_tray_reload();
        unsafe {
            CoUninitialize();
        }
        return;
    };

    run_tray_event_loop();

    unsafe {
        CoUninitialize();
    }
}

fn run_tray_event_loop() {
    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };

    let cls = WNDCLASSW {
        lpfnWndProc: Some(tray_host_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: TRAY_MESSAGE_WINDOW_CLASS,
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&cls);
    }

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            TRAY_MESSAGE_WINDOW_CLASS,
            w!("Quick Screen Switch Tray Host"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }) else {
        return;
    };

    let (hicon, owns_icon) = match icon::create_tray_icon() {
        Some(ic) => (ic, true),
        None => {
            let fallback = unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() };
            (fallback, false)
        }
    };

    let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let cfg = AppConfig::load_default()
        .map(|(c, _)| c)
        .unwrap_or_default();

    // Warm capability cache once at startup
    let _ = list_topology();

    let mut state = TrayDaemonState {
        hwnd,
        hicon,
        owns_icon,
        taskbar_created_msg,
        cfg,
        registered_hotkeys: HashMap::new(),
    };

    add_shell_tray_icon(state.hwnd, state.hicon);
    rebind_hotkeys(&mut state);

    DAEMON.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn add_shell_tray_icon(hwnd: HWND, hicon: HICON) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_UID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAYICON,
        hIcon: hicon,
        ..Default::default()
    };

    let tip = "Quick Screen Switch";
    for (dst, src) in nid.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
        *dst = src;
    }

    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn remove_shell_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_UID,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn unregister_all_hotkeys(state: &mut TrayDaemonState) {
    for &id in state.registered_hotkeys.keys() {
        unsafe {
            let _ = UnregisterHotKey(Some(state.hwnd), id);
        }
    }
    state.registered_hotkeys.clear();
}

fn rebind_hotkeys(state: &mut TrayDaemonState) {
    unregister_all_hotkeys(state);

    let mut next_id: i32 = 1;
    for (preset_name, preset) in &state.cfg.presets {
        if let Some(ref hk_str) = preset.hotkey
            && let Ok(spec) = HotkeySpec::from_str(hk_str)
        {
            let (mods, vk) = spec.to_win32();
            let id = next_id;
            next_id += 1;
            let ok = unsafe { RegisterHotKey(Some(state.hwnd), id, mods, vk).is_ok() };
            if ok {
                state
                    .registered_hotkeys
                    .insert(id, HotkeyAction::Preset(preset_name.clone()));
            }
        }
    }

    if let Some(ref cycle_str) = state.cfg.settings.cycle_hotkey
        && let Ok(spec) = HotkeySpec::from_str(cycle_str)
    {
        let (mods, vk) = spec.to_win32();
        let ok = unsafe { RegisterHotKey(Some(state.hwnd), CYCLE_HOTKEY_ID, mods, vk).is_ok() };
        if ok {
            state
                .registered_hotkeys
                .insert(CYCLE_HOTKEY_ID, HotkeyAction::CycleFavorites);
        }
    }
}

fn execute_hotkey_action(action: HotkeyAction, cfg: AppConfig) {
    match action {
        HotkeyAction::Preset(name) => {
            popup::apply_preset_with_safety_pill(&name, &cfg);
        }
        HotkeyAction::CycleFavorites => {
            let snapshot = capture_display_snapshot(Some(&cfg)).ok();
            let old_primary_id: Option<MonitorId> = snapshot
                .as_ref()
                .and_then(|s| s.topology.primary_monitor().map(|m| m.id.clone()));
            let old_bounds = snapshot
                .as_ref()
                .and_then(|s| PrimaryScreenBounds::from_topology(&s.topology));

            if let Ok((applied_name, _, _)) = preset_cycle(None, &[], true, false)
                && cfg.settings.notifications
                && let (Some(snap), Some(prev_id), Some(bounds)) =
                    (snapshot, old_primary_id, old_bounds)
                && let Ok(new_topo) = list_topology()
            {
                let new_primary_id = new_topo.primary_monitor().map(|m| &m.id);
                if new_primary_id != Some(&prev_id) {
                    show_undo_safety_pill(
                        bounds,
                        applied_name,
                        snap,
                        cfg.settings.language.resolve(),
                    );
                }
            }
        }
    }
}

unsafe extern "system" fn tray_host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAYICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                WM_LBUTTONDBLCLK => {
                    popup::close_tray_popup();
                    popup::launch_or_focus_editor(false);
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU => {
                    let mut pt = POINT::default();
                    let _ = unsafe { GetCursorPos(&mut pt) };
                    popup::show_tray_popup(hwnd, pt);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            let action_and_cfg = DAEMON.with(|cell| {
                let borrow = cell.borrow();
                let st = borrow.as_ref()?;
                let act = st.registered_hotkeys.get(&id)?.clone();
                Some((act, st.cfg.clone()))
            });
            if let Some((act, cfg)) = action_and_cfg {
                popup::close_tray_popup();
                execute_hotkey_action(act, cfg);
            }
            LRESULT(0)
        }
        WM_QSS_RELOAD_CONFIG => {
            DAEMON.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if let Ok((new_cfg, _)) = AppConfig::load_default() {
                        st.cfg = new_cfg;
                    }
                    rebind_hotkeys(st);
                }
            });
            LRESULT(0)
        }
        WM_QSS_OPEN_EDITOR => {
            popup::close_tray_popup();
            popup::launch_or_focus_editor(false);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            let _ = list_topology();
            LRESULT(0)
        }
        WM_CLOSE => {
            popup::close_tray_popup();
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            popup::close_tray_popup();
            DAEMON.with(|cell| {
                if let Some(mut st) = cell.borrow_mut().take() {
                    unregister_all_hotkeys(&mut st);
                    remove_shell_tray_icon(st.hwnd);
                    if st.owns_icon && !st.hicon.is_invalid() {
                        unsafe {
                            let _ = DestroyIcon(st.hicon);
                        }
                    }
                }
            });
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        other => {
            let is_taskbar_recreated = DAEMON.with(|cell| {
                cell.borrow().as_ref().is_some_and(|st| {
                    st.taskbar_created_msg != 0 && other == st.taskbar_created_msg
                })
            });
            if is_taskbar_recreated {
                DAEMON.with(|cell| {
                    if let Some(st) = cell.borrow().as_ref() {
                        add_shell_tray_icon(st.hwnd, st.hicon);
                    }
                });
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}
