use qss_core::win32::d2d::{D2dEngine, LayeredSurface, rect_f, rgba};
use qss_core::{
    AppConfig, HdrAction, Locale, MonitorId, PrimaryScreenBounds, ToggleMonitorOptions, Topology,
    capture_display_snapshot, focus_existing_gui_window, is_autostart_enabled, list_topology,
    monitor_set_hdr, monitor_set_primary, monitor_toggle, preset_apply, resolve_gui_exe_path,
    set_autostart_enabled, show_undo_safety_pill,
};
use std::cell::RefCell;
use std::process::Command;
use std::sync::Once;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos,
    IDC_ARROW, IDC_HAND, IsWindow, LoadCursorW, PostMessageW, RegisterClassW, SW_SHOW, SetCursor,
    SetForegroundWindow, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_CLOSE, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

const POPUP_CLASS_NAME: PCWSTR = w!("QssAppleTrayPopupWindow");
static REGISTER_POPUP_CLASS: Once = Once::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PopupTab {
    Presets,
    Monitors,
}

#[derive(Debug, Clone)]
enum HitTarget {
    OpenEditor,
    SwitchTab(PopupTab),
    ApplyPreset(String),
    ToggleMonitor(String),
    MakePrimary(String),
    ToggleHdr(String),
    SaveCurrentAsPreset,
    ToggleAutostart,
    QuitTray,
}

#[derive(Debug, Clone)]
struct HitZone {
    rect: D2D_RECT_F,
    target: HitTarget,
}

#[derive(Clone, Copy)]
struct PopupPalette {
    sidebar_bg: u32,
    grouped_bg: u32,
    card_bg: u32,
    inset_well_bg: u32,
    hover_bg: u32,
    border: u32,
    hairline: u32,
    text: u32,
    muted: u32,
    blue: u32,
    blue_bright: u32,
    green: u32,
    green_bg: u32,
    green_text: u32,
    amber: u32,
    amber_bg: u32,
    red: u32,
}

impl PopupPalette {
    const fn for_theme(dark: bool) -> Self {
        if dark {
            Self {
                sidebar_bg: 0x1E1E20,
                grouped_bg: 0x242427,
                card_bg: 0x2C2C30,
                inset_well_bg: 0x161618,
                hover_bg: 0x36363B,
                border: 0x3E3E44,
                hairline: 0x2E2E33,
                text: 0xF5F5F7,
                muted: 0xAEAEB2,
                blue: 0x0066CC,
                blue_bright: 0x4DA3FF,
                green: 0x4ADE80,
                green_bg: 0x14532D,
                green_text: 0xBBF7D0,
                amber: 0xFBBF24,
                amber_bg: 0x451A03,
                red: 0xFB7185,
            }
        } else {
            Self {
                sidebar_bg: 0xF5F5F7,
                grouped_bg: 0xFFFFFF,
                card_bg: 0xFFFFFF,
                inset_well_bg: 0xE5E5EA,
                hover_bg: 0xEFEFF4,
                border: 0xD2D2D7,
                hairline: 0xE5E5EA,
                text: 0x1D1D1F,
                muted: 0x6E6E73,
                blue: 0x0066CC,
                blue_bright: 0x0066CC,
                green: 0x16A34A,
                green_bg: 0xDCFCE7,
                green_text: 0x166534,
                amber: 0xD97706,
                amber_bg: 0xFEF3C7,
                red: 0xDC2626,
            }
        }
    }
}

struct PopupInstance {
    hwnd: HWND,
    owner_hwnd: HWND,
    d2d: D2dEngine,
    surface: LayeredSurface,
    win_x: i32,
    win_y: i32,
    dpi: f32,
    anchor_pt: POINT,
    cfg: AppConfig,
    topology: Topology,
    autostart: bool,
    tab: PopupTab,
    scroll_index: usize,
    hit_zones: Vec<HitZone>,
    hovered_idx: Option<usize>,
    list_area: D2D_RECT_F,
}

thread_local! {
    static ACTIVE_POPUP: RefCell<Option<PopupInstance>> = const { RefCell::new(None) };
}

/// Spawns (or focuses) `qss-gui.exe`, optionally passing `--new-from-current`.
pub fn launch_or_focus_editor(new_from_current: bool) {
    if !new_from_current && focus_existing_gui_window() {
        return;
    }
    if let Some(gui_exe) = resolve_gui_exe_path() {
        let mut cmd = Command::new(gui_exe);
        if new_from_current {
            cmd.arg("--new-from-current");
        }
        let _ = cmd.spawn();
    }
}

/// Applies `preset_name` and spawns the 8-second Dynamic Island safety Undo pill on the
/// previous primary monitor whenever `★ Primary` moved to another screen and `notifications` is on.
pub fn apply_preset_with_safety_pill(preset_name: &str, cfg: &AppConfig) {
    let snapshot = capture_display_snapshot(Some(cfg)).ok();
    let old_primary_id: Option<MonitorId> = snapshot
        .as_ref()
        .and_then(|s| s.topology.primary_monitor().map(|m| m.id.clone()));
    let old_bounds = snapshot
        .as_ref()
        .and_then(|s| PrimaryScreenBounds::from_topology(&s.topology));

    if preset_apply(None, preset_name, true, false).is_ok()
        && cfg.settings.notifications
        && let (Some(snap), Some(prev_id), Some(bounds)) = (snapshot, old_primary_id, old_bounds)
        && let Ok(new_topo) = list_topology()
    {
        let new_primary_id = new_topo.primary_monitor().map(|m| &m.id);
        if new_primary_id != Some(&prev_id) {
            let locale = cfg.settings.language.resolve();
            show_undo_safety_pill(bounds, preset_name.to_string(), snap, locale);
        }
    }
}

/// Closes any currently open System Tray popup window and frees its Direct2D/DIB buffers.
pub fn close_tray_popup() {
    let old = ACTIVE_POPUP.with(|cell| cell.borrow_mut().take());
    if let Some(inst) = old {
        unsafe {
            if IsWindow(Some(inst.hwnd)).as_bool() {
                let _ = DestroyWindow(inst.hwnd);
            }
        }
    }
}

/// Toggles or opens the Apple Control Center Direct2D System Tray popover near `anchor_pt`.
pub fn show_tray_popup(owner_hwnd: HWND, anchor_pt: POINT) {
    let already_open = ACTIVE_POPUP.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|p| unsafe { IsWindow(Some(p.hwnd)).as_bool() })
    });
    if already_open {
        close_tray_popup();
        return;
    }

    ensure_popup_class_registered();

    let cfg = AppConfig::load_default()
        .map(|(c, _)| c)
        .unwrap_or_default();
    let topology = list_topology().unwrap_or_default();
    let autostart = is_autostart_enabled();
    let Ok(d2d) = D2dEngine::new() else {
        return;
    };

    let dpi = query_dpi_at_point(owner_hwnd, anchor_pt);
    let default_tab = if cfg.presets.is_empty() && !topology.monitors.is_empty() {
        PopupTab::Monitors
    } else {
        PopupTab::Presets
    };

    let (surf_w, surf_h) = compute_surface_dimensions(&cfg, &topology, default_tab, dpi);
    let Some(surface) = LayeredSurface::new(surf_w, surf_h) else {
        return;
    };

    let (win_x, win_y) = position_near_tray(anchor_pt, surf_w, surf_h, dpi);

    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            POPUP_CLASS_NAME,
            w!("Quick Screen Switch Tray"),
            WS_POPUP,
            win_x,
            win_y,
            surf_w,
            surf_h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }) else {
        return;
    };

    let mut inst = PopupInstance {
        hwnd,
        owner_hwnd,
        d2d,
        surface,
        win_x,
        win_y,
        dpi,
        anchor_pt,
        cfg,
        topology,
        autostart,
        tab: default_tab,
        scroll_index: 0,
        hit_zones: Vec::new(),
        hovered_idx: None,
        list_area: rect_f(0.0, 0.0, 0.0, 0.0),
    };
    render_popup(&mut inst);

    ACTIVE_POPUP.with(|cell| {
        *cell.borrow_mut() = Some(inst);
    });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn ensure_popup_class_registered() {
    REGISTER_POPUP_CLASS.call_once(|| unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let cls = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(popup_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: POPUP_CLASS_NAME,
            ..Default::default()
        };
        let _ = RegisterClassW(&cls);
    });
}

fn query_dpi_at_point(fallback_hwnd: HWND, pt: POINT) -> f32 {
    if let Ok(topo) = list_topology() {
        for m in topo.monitors.iter().filter(|m| m.is_active) {
            if let Some(res) = m.desktop_resolution() {
                let right = m.position.x + res.width as i32;
                let bottom = m.position.y + res.height as i32;
                if pt.x >= m.position.x && pt.x < right && pt.y >= m.position.y && pt.y < bottom {
                    return (m.scale_percent.clamp(100, 300) as f32) / 100.0;
                }
            }
        }
    }
    let raw = unsafe { GetDpiForWindow(fallback_hwnd) };
    if raw >= 96 {
        (raw as f32 / 96.0).clamp(1.0, 3.0)
    } else {
        1.0
    }
}

const MAX_VISIBLE_ROWS: usize = 6;

fn item_count_for_tab(cfg: &AppConfig, topology: &Topology, tab: PopupTab) -> usize {
    match tab {
        PopupTab::Presets => cfg.presets.len().max(1),
        PopupTab::Monitors => topology.monitors.len().max(1),
    }
}

fn compute_surface_dimensions(
    cfg: &AppConfig,
    topology: &Topology,
    tab: PopupTab,
    dpi: f32,
) -> (i32, i32) {
    let rows = item_count_for_tab(cfg, topology, tab).min(MAX_VISIBLE_ROWS);
    let row_h = match tab {
        PopupTab::Presets => 40.0 * dpi,
        PopupTab::Monitors => 46.0 * dpi,
    };
    let shadow_pad = (16.0 * dpi).ceil();
    let card_w = (348.0 * dpi).ceil();
    // Top pad (14) + header (32) + gap (10) + segmented (34) + gap (10) + list (rows * row_h) + gap (10) + actions (3 * 36) + bottom pad (14)
    let card_h =
        (14.0 + 32.0 + 10.0 + 34.0 + 10.0 + 10.0 + 108.0 + 14.0) * dpi + (rows as f32) * row_h;

    let surf_w = (card_w + shadow_pad * 2.0).ceil() as i32;
    let surf_h = (card_h + shadow_pad * 2.0).ceil() as i32;
    (surf_w, surf_h)
}

fn position_near_tray(anchor: POINT, surf_w: i32, surf_h: i32, dpi: f32) -> (i32, i32) {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work: RECT = unsafe {
        let hmon = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    };

    let margin = (6.0 * dpi).round() as i32;
    let mut x = anchor.x - surf_w / 2;
    let mut y = anchor.y - surf_h - margin;

    if y < work.top {
        y = (work.bottom - surf_h - margin).max(work.top);
    }
    if x + surf_w > work.right - margin {
        x = work.right - surf_w - margin;
    }
    if x < work.left + margin {
        x = work.left + margin;
    }
    if y + surf_h > work.bottom - margin {
        y = (work.bottom - surf_h - margin).max(work.top);
    }

    (x, y)
}

fn rebuild_geometry_if_needed(inst: &mut PopupInstance) {
    let (new_w, new_h) = compute_surface_dimensions(&inst.cfg, &inst.topology, inst.tab, inst.dpi);
    if (new_w != inst.surface.width || new_h != inst.surface.height)
        && let Some(new_surf) = LayeredSurface::new(new_w, new_h)
    {
        inst.surface = new_surf;
        let (nx, ny) = position_near_tray(inst.anchor_pt, new_w, new_h, inst.dpi);
        inst.win_x = nx;
        inst.win_y = ny;
    }
}

fn render_popup(inst: &mut PopupInstance) {
    let dpi = inst.dpi;
    let dark = inst.cfg.settings.theme.is_dark();
    let pal = PopupPalette::for_theme(dark);
    let locale = inst.cfg.settings.language.resolve();
    let s = locale.strings();

    let pad = (16.0 * dpi).ceil();
    let card_rect = rect_f(
        pad,
        pad,
        inst.surface.width as f32 - pad,
        inst.surface.height as f32 - pad,
    );
    let inner_left = card_rect.left + 14.0 * dpi;
    let inner_right = card_rect.right - 14.0 * dpi;

    let mut zones: Vec<HitZone> = Vec::new();
    let hovered_idx = inst.hovered_idx;

    let presets_vec: Vec<(String, qss_core::Preset)> = inst
        .cfg
        .presets
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let monitors_vec = inst.topology.monitors.clone();

    let total_items = match inst.tab {
        PopupTab::Presets => presets_vec.len().max(1),
        PopupTab::Monitors => monitors_vec.len().max(1),
    };
    let visible_rows = total_items.min(MAX_VISIBLE_ROWS);
    if inst.scroll_index + visible_rows > total_items {
        inst.scroll_index = total_items.saturating_sub(visible_rows);
    }
    let scroll_idx = inst.scroll_index;
    let tab = inst.tab;
    let autostart = inst.autostart;
    let active_monitors_count = monitors_vec.iter().filter(|m| m.is_active).count();

    let mut out_list_rect = rect_f(0.0, 0.0, 0.0, 0.0);

    let _ = inst.d2d.draw_on(&mut inst.surface, |eng| {
        let card_r = 16.0 * dpi;
        eng.draw_soft_shadow(
            card_rect,
            card_r,
            14.0 * dpi,
            if dark { 0.55 } else { 0.24 },
        );
        eng.fill_rounded_rect(card_rect, card_r, rgba(pal.sidebar_bg, 0.98));
        eng.stroke_rounded_rect(card_rect, card_r, 1.0 * dpi, rgba(pal.border, 1.0));

        // 1. Header
        let hdr_top = card_rect.top + 14.0 * dpi;
        let hdr_bottom = hdr_top + 32.0 * dpi;
        let editor_label = match locale {
            Locale::Fr => "Éditeur",
            Locale::En => "Editor",
        };
        let btn_fmt = eng.text_format(
            false,
            11.5 * dpi,
            600,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let ed_w = (eng.measure_text_width(editor_label, &btn_fmt) + 22.0 * dpi).max(64.0 * dpi);
        let ed_rect = rect_f(
            inner_right - ed_w,
            hdr_top + 3.0 * dpi,
            inner_right,
            hdr_bottom - 3.0 * dpi,
        );
        let ed_idx = zones.len();
        zones.push(HitZone {
            rect: ed_rect,
            target: HitTarget::OpenEditor,
        });
        let ed_bg = if hovered_idx == Some(ed_idx) {
            pal.hover_bg
        } else {
            pal.grouped_bg
        };
        eng.fill_rounded_rect(ed_rect, 8.0 * dpi, rgba(ed_bg, 1.0));
        eng.stroke_rounded_rect(ed_rect, 8.0 * dpi, 1.0 * dpi, rgba(pal.border, 1.0));
        eng.draw_text(editor_label, &btn_fmt, ed_rect, rgba(pal.blue_bright, 1.0));

        let title_fmt = eng.text_format(
            false,
            13.5 * dpi,
            600,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let sub_fmt = eng.text_format(
            true,
            10.0 * dpi,
            500,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        eng.draw_text(
            "Quick Screen Switch",
            &title_fmt,
            rect_f(
                inner_left + 2.0 * dpi,
                hdr_top,
                ed_rect.left - 8.0 * dpi,
                hdr_top + 18.0 * dpi,
            ),
            rgba(pal.text, 1.0),
        );
        let sub_str = match locale {
            Locale::Fr => format!(
                "v{} · {active_monitors_count}/{} actifs",
                env!("CARGO_PKG_VERSION"),
                monitors_vec.len()
            ),
            Locale::En => format!(
                "v{} · {active_monitors_count}/{} active",
                env!("CARGO_PKG_VERSION"),
                monitors_vec.len()
            ),
        };
        eng.draw_text(
            &sub_str,
            &sub_fmt,
            rect_f(
                inner_left + 2.0 * dpi,
                hdr_top + 18.0 * dpi,
                ed_rect.left - 8.0 * dpi,
                hdr_bottom,
            ),
            rgba(pal.muted, 1.0),
        );

        // 2. Apple Segmented Control: Presets (N) | Écrans (M)
        let seg_top = hdr_bottom + 10.0 * dpi;
        let seg_h = 34.0 * dpi;
        let seg_rect = rect_f(inner_left, seg_top, inner_right, seg_top + seg_h);
        eng.fill_rounded_rect(seg_rect, 11.0 * dpi, rgba(pal.inset_well_bg, 1.0));
        eng.stroke_rounded_rect(seg_rect, 11.0 * dpi, 1.0 * dpi, rgba(pal.hairline, 1.0));

        let seg_mid = (seg_rect.left + seg_rect.right) * 0.5;
        let tab1_rect = rect_f(
            seg_rect.left + 3.0 * dpi,
            seg_rect.top + 3.0 * dpi,
            seg_mid - 1.5 * dpi,
            seg_rect.bottom - 3.0 * dpi,
        );
        let tab2_rect = rect_f(
            seg_mid + 1.5 * dpi,
            seg_rect.top + 3.0 * dpi,
            seg_rect.right - 3.0 * dpi,
            seg_rect.bottom - 3.0 * dpi,
        );

        let t1_idx = zones.len();
        zones.push(HitZone {
            rect: tab1_rect,
            target: HitTarget::SwitchTab(PopupTab::Presets),
        });
        let t2_idx = zones.len();
        zones.push(HitZone {
            rect: tab2_rect,
            target: HitTarget::SwitchTab(PopupTab::Monitors),
        });

        if tab == PopupTab::Presets {
            eng.fill_rounded_rect(tab1_rect, 8.0 * dpi, rgba(pal.card_bg, 1.0));
        } else if hovered_idx == Some(t1_idx) {
            eng.fill_rounded_rect(tab1_rect, 8.0 * dpi, rgba(pal.hover_bg, 0.55));
        }
        if tab == PopupTab::Monitors {
            eng.fill_rounded_rect(tab2_rect, 8.0 * dpi, rgba(pal.card_bg, 1.0));
        } else if hovered_idx == Some(t2_idx) {
            eng.fill_rounded_rect(tab2_rect, 8.0 * dpi, rgba(pal.hover_bg, 0.55));
        }

        let tab_active_fmt = eng.text_format(
            false,
            12.0 * dpi,
            600,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let tab_idle_fmt = eng.text_format(
            false,
            12.0 * dpi,
            500,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;

        let tab1_label = format!("Presets ({})", presets_vec.len());
        let tab2_label = match locale {
            Locale::Fr => format!("Écrans ({})", monitors_vec.len()),
            Locale::En => format!("Displays ({})", monitors_vec.len()),
        };

        eng.draw_text(
            &tab1_label,
            if tab == PopupTab::Presets {
                &tab_active_fmt
            } else {
                &tab_idle_fmt
            },
            tab1_rect,
            rgba(
                if tab == PopupTab::Presets {
                    pal.text
                } else {
                    pal.muted
                },
                1.0,
            ),
        );
        eng.draw_text(
            &tab2_label,
            if tab == PopupTab::Monitors {
                &tab_active_fmt
            } else {
                &tab_idle_fmt
            },
            tab2_rect,
            rgba(
                if tab == PopupTab::Monitors {
                    pal.text
                } else {
                    pal.muted
                },
                1.0,
            ),
        );

        // 3. Scrollable Inset Grouped List
        let row_h = match tab {
            PopupTab::Presets => 40.0 * dpi,
            PopupTab::Monitors => 46.0 * dpi,
        };
        let list_top = seg_rect.bottom + 10.0 * dpi;
        let list_h = (visible_rows as f32) * row_h;
        let list_rect = rect_f(inner_left, list_top, inner_right, list_top + list_h);
        out_list_rect = list_rect;

        eng.fill_rounded_rect(list_rect, 12.0 * dpi, rgba(pal.grouped_bg, 1.0));
        eng.stroke_rounded_rect(list_rect, 12.0 * dpi, 1.0 * dpi, rgba(pal.hairline, 1.0));

        let row_name_fmt = eng.text_format(
            false,
            12.5 * dpi,
            600,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let row_reg_fmt = eng.text_format(
            false,
            12.5 * dpi,
            500,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let mono_right_fmt = eng.text_format(
            true,
            10.5 * dpi,
            500,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let badge_fmt = eng.text_format(
            false,
            9.5 * dpi,
            700,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;

        match tab {
            PopupTab::Presets => {
                if presets_vec.is_empty() {
                    let row_r = rect_f(
                        list_rect.left + 2.0 * dpi,
                        list_rect.top + 2.0 * dpi,
                        list_rect.right - 2.0 * dpi,
                        list_rect.bottom - 2.0 * dpi,
                    );
                    let idx = zones.len();
                    zones.push(HitZone {
                        rect: row_r,
                        target: HitTarget::OpenEditor,
                    });
                    if hovered_idx == Some(idx) {
                        eng.fill_rounded_rect(row_r, 10.0 * dpi, rgba(pal.hover_bg, 1.0));
                    }
                    let empty_msg = match locale {
                        Locale::Fr => "Aucun preset — Créer dans l'éditeur…",
                        Locale::En => "No presets yet — Create in editor…",
                    };
                    eng.draw_text(
                        empty_msg,
                        &row_reg_fmt,
                        rect_f(
                            row_r.left + 12.0 * dpi,
                            row_r.top,
                            row_r.right - 12.0 * dpi,
                            row_r.bottom,
                        ),
                        rgba(pal.blue_bright, 1.0),
                    );
                } else {
                    for vis_i in 0..visible_rows {
                        let item_i = scroll_idx + vis_i;
                        let Some((p_name, preset)) = presets_vec.get(item_i) else {
                            break;
                        };
                        let r_top = list_rect.top + (vis_i as f32) * row_h;
                        let r_bot = r_top + row_h;
                        let row_r = rect_f(
                            list_rect.left + 2.0 * dpi,
                            r_top + 1.5 * dpi,
                            list_rect.right - 2.0 * dpi,
                            r_bot - 1.5 * dpi,
                        );

                        let is_active = preset.matches_topology(&inst.topology);
                        let z_idx = zones.len();
                        zones.push(HitZone {
                            rect: row_r,
                            target: HitTarget::ApplyPreset(p_name.clone()),
                        });

                        if is_active {
                            eng.fill_rounded_rect(row_r, 9.0 * dpi, rgba(pal.blue, 1.0));
                        } else if hovered_idx == Some(z_idx) {
                            eng.fill_rounded_rect(row_r, 9.0 * dpi, rgba(pal.hover_bg, 1.0));
                        }

                        if vis_i > 0 && !is_active {
                            eng.draw_line(
                                list_rect.left + 10.0 * dpi,
                                r_top,
                                list_rect.right - 10.0 * dpi,
                                r_top,
                                1.0 * dpi,
                                rgba(pal.hairline, 0.85),
                            );
                        }

                        let cy = (r_top + r_bot) * 0.5;
                        let mut left_x = list_rect.left + 12.0 * dpi;

                        if is_active {
                            let dot_r =
                                rect_f(left_x, cy - 4.0 * dpi, left_x + 8.0 * dpi, cy + 4.0 * dpi);
                            eng.fill_rounded_rect(dot_r, 4.0 * dpi, rgba(pal.green, 1.0));
                            left_x += 14.0 * dpi;
                        }

                        let right_text = if let Some(ref hk) = preset.hotkey {
                            hk.clone()
                        } else {
                            let en_cnt = preset.monitors.iter().filter(|m| m.enabled).count();
                            format!("{en_cnt}/{}", preset.monitors.len())
                        };
                        let right_w = (eng.measure_text_width(&right_text, &mono_right_fmt)
                            + 8.0 * dpi)
                            .min(105.0 * dpi);
                        let mut right_edge = list_rect.right - 12.0 * dpi;

                        eng.draw_text(
                            &right_text,
                            &mono_right_fmt,
                            rect_f(right_edge - right_w, r_top, right_edge, r_bot),
                            rgba(if is_active { 0xFFFFFF } else { pal.muted }, 1.0),
                        );
                        right_edge -= right_w + 6.0 * dpi;

                        if is_active {
                            let act_w =
                                eng.measure_text_width(s.active_badge, &badge_fmt) + 14.0 * dpi;
                            let act_rect = rect_f(
                                right_edge - act_w,
                                cy - 9.0 * dpi,
                                right_edge,
                                cy + 9.0 * dpi,
                            );
                            eng.fill_rounded_rect(act_rect, 9.0 * dpi, rgba(pal.green_bg, 1.0));
                            eng.draw_text(
                                s.active_badge,
                                &badge_fmt,
                                act_rect,
                                rgba(pal.green_text, 1.0),
                            );
                            right_edge -= act_w + 8.0 * dpi;
                        }

                        eng.draw_text(
                            p_name,
                            if is_active {
                                &row_name_fmt
                            } else {
                                &row_reg_fmt
                            },
                            rect_f(left_x, r_top, right_edge, r_bot),
                            rgba(if is_active { 0xFFFFFF } else { pal.text }, 1.0),
                        );
                    }
                }
            }
            PopupTab::Monitors => {
                for vis_i in 0..visible_rows {
                    let item_i = scroll_idx + vis_i;
                    let Some(mon) = monitors_vec.get(item_i) else {
                        break;
                    };
                    let r_top = list_rect.top + (vis_i as f32) * row_h;
                    let r_bot = r_top + row_h;
                    let cy = (r_top + r_bot) * 0.5;

                    if vis_i > 0 {
                        eng.draw_line(
                            list_rect.left + 10.0 * dpi,
                            r_top,
                            list_rect.right - 10.0 * dpi,
                            r_top,
                            1.0 * dpi,
                            rgba(pal.hairline, 0.85),
                        );
                    }

                    let short_id = mon.id.short_id();

                    // Left checkbox toggle (20x20)
                    let chk_rect = rect_f(
                        list_rect.left + 12.0 * dpi,
                        cy - 9.5 * dpi,
                        list_rect.left + 31.0 * dpi,
                        cy + 9.5 * dpi,
                    );
                    let chk_idx = zones.len();
                    zones.push(HitZone {
                        rect: rect_f(
                            list_rect.left + 6.0 * dpi,
                            r_top + 2.0 * dpi,
                            list_rect.left + 37.0 * dpi,
                            r_bot - 2.0 * dpi,
                        ),
                        target: HitTarget::ToggleMonitor(short_id.clone()),
                    });
                    if mon.is_active {
                        eng.fill_rounded_rect(chk_rect, 5.5 * dpi, rgba(pal.blue, 1.0));
                        // Crisp checkmark
                        eng.draw_line(
                            chk_rect.left + 4.8 * dpi,
                            cy + 0.5 * dpi,
                            chk_rect.left + 8.3 * dpi,
                            cy + 4.0 * dpi,
                            1.8 * dpi,
                            rgba(0xFFFFFF, 1.0),
                        );
                        eng.draw_line(
                            chk_rect.left + 8.3 * dpi,
                            cy + 4.0 * dpi,
                            chk_rect.right - 4.3 * dpi,
                            cy - 4.0 * dpi,
                            1.8 * dpi,
                            rgba(0xFFFFFF, 1.0),
                        );
                    } else {
                        let bg = if hovered_idx == Some(chk_idx) {
                            pal.hover_bg
                        } else {
                            pal.inset_well_bg
                        };
                        eng.fill_rounded_rect(chk_rect, 5.5 * dpi, rgba(bg, 1.0));
                        eng.stroke_rounded_rect(
                            chk_rect,
                            5.5 * dpi,
                            1.0 * dpi,
                            rgba(pal.border, 1.0),
                        );
                    }

                    let mut right_edge = list_rect.right - 10.0 * dpi;

                    // Right inline Primary star button (`★` or `☆`) when active
                    if mon.is_active {
                        let star_w = 28.0 * dpi;
                        let star_h = 22.0 * dpi;
                        let star_rect = rect_f(
                            right_edge - star_w,
                            cy - star_h * 0.5,
                            right_edge,
                            cy + star_h * 0.5,
                        );
                        if mon.is_primary {
                            eng.fill_rounded_rect(star_rect, 7.0 * dpi, rgba(pal.green_bg, 1.0));
                            eng.draw_text(
                                "★",
                                &row_name_fmt,
                                rect_f(
                                    star_rect.left + 7.5 * dpi,
                                    star_rect.top - 1.0 * dpi,
                                    star_rect.right,
                                    star_rect.bottom,
                                ),
                                rgba(pal.green, 1.0),
                            );
                        } else {
                            let s_idx = zones.len();
                            zones.push(HitZone {
                                rect: star_rect,
                                target: HitTarget::MakePrimary(short_id.clone()),
                            });
                            let s_bg = if hovered_idx == Some(s_idx) {
                                pal.hover_bg
                            } else {
                                pal.card_bg
                            };
                            eng.fill_rounded_rect(star_rect, 7.0 * dpi, rgba(s_bg, 1.0));
                            eng.stroke_rounded_rect(
                                star_rect,
                                7.0 * dpi,
                                1.0 * dpi,
                                rgba(pal.border, 1.0),
                            );
                            eng.draw_text(
                                "☆",
                                &row_reg_fmt,
                                rect_f(
                                    star_rect.left + 7.5 * dpi,
                                    star_rect.top - 1.0 * dpi,
                                    star_rect.right,
                                    star_rect.bottom,
                                ),
                                rgba(pal.muted, 1.0),
                            );
                        }
                        right_edge -= star_w + 6.0 * dpi;
                    }

                    // Inline HDR toggle pill when supported & active
                    if mon.is_active && mon.hdr_supported {
                        let hdr_w = 38.0 * dpi;
                        let hdr_h = 22.0 * dpi;
                        let hdr_rect = rect_f(
                            right_edge - hdr_w,
                            cy - hdr_h * 0.5,
                            right_edge,
                            cy + hdr_h * 0.5,
                        );
                        let h_idx = zones.len();
                        zones.push(HitZone {
                            rect: hdr_rect,
                            target: HitTarget::ToggleHdr(short_id.clone()),
                        });
                        if mon.hdr_enabled {
                            eng.fill_rounded_rect(hdr_rect, 7.0 * dpi, rgba(pal.amber_bg, 1.0));
                            eng.stroke_rounded_rect(
                                hdr_rect,
                                7.0 * dpi,
                                1.0 * dpi,
                                rgba(pal.amber, 0.85),
                            );
                            eng.draw_text("HDR", &badge_fmt, hdr_rect, rgba(pal.amber, 1.0));
                        } else {
                            let h_bg = if hovered_idx == Some(h_idx) {
                                pal.hover_bg
                            } else {
                                pal.card_bg
                            };
                            eng.fill_rounded_rect(hdr_rect, 7.0 * dpi, rgba(h_bg, 1.0));
                            eng.stroke_rounded_rect(
                                hdr_rect,
                                7.0 * dpi,
                                1.0 * dpi,
                                rgba(pal.border, 1.0),
                            );
                            eng.draw_text("HDR", &badge_fmt, hdr_rect, rgba(pal.muted, 1.0));
                        }
                        right_edge -= hdr_w + 6.0 * dpi;
                    }

                    // Monitor name + connector/Hz subtitle (clicking name also toggles active state)
                    let text_left = chk_rect.right + 10.0 * dpi;
                    let label_hit =
                        rect_f(text_left, r_top + 2.0 * dpi, right_edge, r_bot - 2.0 * dpi);
                    zones.push(HitZone {
                        rect: label_hit,
                        target: HitTarget::ToggleMonitor(short_id),
                    });

                    let disp_name = if mon.friendly_name.is_empty() {
                        mon.id.short_id()
                    } else {
                        mon.friendly_name.clone()
                    };
                    let detail = if mon.is_active {
                        match (mon.desktop_resolution(), mon.effective_refresh_hz()) {
                            (Some(r), Some(hz)) => {
                                format!(
                                    "{} · {}×{} @ {hz}Hz",
                                    mon.short_connector(),
                                    r.width,
                                    r.height
                                )
                            }
                            (Some(r), None) => {
                                format!("{} · {}×{}", mon.short_connector(), r.width, r.height)
                            }
                            _ => mon.short_connector().to_string(),
                        }
                    } else {
                        format!("{} · {}", mon.short_connector(), s.tray_off_tag)
                    };

                    eng.draw_text(
                        &disp_name,
                        if mon.is_active {
                            &row_name_fmt
                        } else {
                            &row_reg_fmt
                        },
                        rect_f(text_left, r_top + 5.0 * dpi, right_edge, cy + 2.0 * dpi),
                        rgba(if mon.is_active { pal.text } else { pal.muted }, 1.0),
                    );
                    eng.draw_text(
                        &detail,
                        &sub_fmt,
                        rect_f(text_left, cy + 1.0 * dpi, right_edge, r_bot - 5.0 * dpi),
                        rgba(pal.muted, 1.0),
                    );
                }
            }
        }

        // Subtle scrollbar thumb if total_items > MAX_VISIBLE_ROWS
        if total_items > visible_rows {
            let track_h = list_h - 10.0 * dpi;
            let thumb_h = (track_h * (visible_rows as f32 / total_items as f32)).max(18.0 * dpi);
            let max_scroll = (total_items - visible_rows) as f32;
            let thumb_y =
                list_rect.top + 5.0 * dpi + (track_h - thumb_h) * (scroll_idx as f32 / max_scroll);
            let thumb_r = rect_f(
                list_rect.right - 5.5 * dpi,
                thumb_y,
                list_rect.right - 2.5 * dpi,
                thumb_y + thumb_h,
            );
            eng.fill_rounded_rect(thumb_r, 1.5 * dpi, rgba(pal.muted, 0.45));
        }

        // 4. Bottom Inset Grouped Actions Card (3 rows x 36px)
        let act_top = list_rect.bottom + 10.0 * dpi;
        let act_row_h = 36.0 * dpi;
        let act_rect = rect_f(inner_left, act_top, inner_right, act_top + act_row_h * 3.0);
        eng.fill_rounded_rect(act_rect, 12.0 * dpi, rgba(pal.grouped_bg, 1.0));
        eng.stroke_rounded_rect(act_rect, 12.0 * dpi, 1.0 * dpi, rgba(pal.hairline, 1.0));

        // Row A: Save current display...
        let r1 = rect_f(
            act_rect.left + 2.0 * dpi,
            act_top + 1.5 * dpi,
            act_rect.right - 2.0 * dpi,
            act_top + act_row_h - 1.5 * dpi,
        );
        let r1_idx = zones.len();
        zones.push(HitZone {
            rect: r1,
            target: HitTarget::SaveCurrentAsPreset,
        });
        if hovered_idx == Some(r1_idx) {
            eng.fill_rounded_rect(r1, 9.0 * dpi, rgba(pal.hover_bg, 1.0));
        }
        eng.draw_text(
            s.tray_save_current,
            &row_reg_fmt,
            rect_f(
                act_rect.left + 12.0 * dpi,
                r1.top,
                act_rect.right - 12.0 * dpi,
                r1.bottom,
            ),
            rgba(pal.text, 1.0),
        );

        eng.draw_line(
            act_rect.left + 10.0 * dpi,
            act_top + act_row_h,
            act_rect.right - 10.0 * dpi,
            act_top + act_row_h,
            1.0 * dpi,
            rgba(pal.hairline, 0.85),
        );

        // Row B: Autostart toggle switch
        let r2 = rect_f(
            act_rect.left + 2.0 * dpi,
            act_top + act_row_h + 1.5 * dpi,
            act_rect.right - 2.0 * dpi,
            act_top + act_row_h * 2.0 - 1.5 * dpi,
        );
        let r2_idx = zones.len();
        zones.push(HitZone {
            rect: r2,
            target: HitTarget::ToggleAutostart,
        });
        if hovered_idx == Some(r2_idx) {
            eng.fill_rounded_rect(r2, 9.0 * dpi, rgba(pal.hover_bg, 0.6));
        }
        let r2_cy = (r2.top + r2.bottom) * 0.5;
        let sw_w = 36.0 * dpi;
        let sw_h = 20.0 * dpi;
        let sw_rect = rect_f(
            act_rect.right - 12.0 * dpi - sw_w,
            r2_cy - sw_h * 0.5,
            act_rect.right - 12.0 * dpi,
            r2_cy + sw_h * 0.5,
        );
        if autostart {
            eng.fill_rounded_rect(sw_rect, sw_h * 0.5, rgba(pal.green_bg, 1.0));
            eng.stroke_rounded_rect(sw_rect, sw_h * 0.5, 1.0 * dpi, rgba(pal.green, 1.0));
            let thumb = rect_f(
                sw_rect.right - 17.5 * dpi,
                r2_cy - 7.0 * dpi,
                sw_rect.right - 3.5 * dpi,
                r2_cy + 7.0 * dpi,
            );
            eng.fill_rounded_rect(thumb, 7.0 * dpi, rgba(pal.green, 1.0));
        } else {
            eng.fill_rounded_rect(sw_rect, sw_h * 0.5, rgba(pal.inset_well_bg, 1.0));
            eng.stroke_rounded_rect(sw_rect, sw_h * 0.5, 1.0 * dpi, rgba(pal.border, 1.0));
            let thumb = rect_f(
                sw_rect.left + 3.5 * dpi,
                r2_cy - 7.0 * dpi,
                sw_rect.left + 17.5 * dpi,
                r2_cy + 7.0 * dpi,
            );
            eng.fill_rounded_rect(thumb, 7.0 * dpi, rgba(pal.muted, 1.0));
        }
        let autostart_short = match locale {
            Locale::Fr => "Lancer au démarrage",
            Locale::En => "Launch at startup",
        };
        eng.draw_text(
            autostart_short,
            &row_reg_fmt,
            rect_f(
                act_rect.left + 12.0 * dpi,
                r2.top,
                sw_rect.left - 10.0 * dpi,
                r2.bottom,
            ),
            rgba(pal.text, 1.0),
        );

        eng.draw_line(
            act_rect.left + 10.0 * dpi,
            act_top + act_row_h * 2.0,
            act_rect.right - 10.0 * dpi,
            act_top + act_row_h * 2.0,
            1.0 * dpi,
            rgba(pal.hairline, 0.85),
        );

        // Row C: Quit Quick Screen Switch
        let r3 = rect_f(
            act_rect.left + 2.0 * dpi,
            act_top + act_row_h * 2.0 + 1.5 * dpi,
            act_rect.right - 2.0 * dpi,
            act_rect.bottom - 1.5 * dpi,
        );
        let r3_idx = zones.len();
        zones.push(HitZone {
            rect: r3,
            target: HitTarget::QuitTray,
        });
        if hovered_idx == Some(r3_idx) {
            eng.fill_rounded_rect(r3, 9.0 * dpi, rgba(pal.hover_bg, 1.0));
        }
        let quit_label = match locale {
            Locale::Fr => "Quitter Quick Screen Switch",
            Locale::En => "Quit Quick Screen Switch",
        };
        eng.draw_text(
            quit_label,
            &row_reg_fmt,
            rect_f(
                act_rect.left + 12.0 * dpi,
                r3.top,
                act_rect.right - 12.0 * dpi,
                r3.bottom,
            ),
            rgba(pal.red, 1.0),
        );

        Ok(())
    });

    inst.hit_zones = zones;
    inst.list_area = out_list_rect;
    inst.surface.present(inst.hwnd, inst.win_x, inst.win_y, 255);
}

fn hit_test(zones: &[HitZone], x: f32, y: f32) -> Option<usize> {
    zones.iter().position(|z| {
        x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom
    })
}

fn handle_click_target(target: HitTarget) {
    match target {
        HitTarget::OpenEditor => {
            close_tray_popup();
            launch_or_focus_editor(false);
        }
        HitTarget::SaveCurrentAsPreset => {
            close_tray_popup();
            launch_or_focus_editor(true);
        }
        HitTarget::QuitTray => {
            let owner = ACTIVE_POPUP.with(|cell| cell.borrow().as_ref().map(|p| p.owner_hwnd));
            close_tray_popup();
            if let Some(hwnd) = owner {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
        HitTarget::ApplyPreset(name) => {
            let cfg = ACTIVE_POPUP
                .with(|cell| cell.borrow().as_ref().map(|p| p.cfg.clone()))
                .unwrap_or_default();
            close_tray_popup();
            apply_preset_with_safety_pill(&name, &cfg);
        }
        HitTarget::SwitchTab(new_tab) => {
            ACTIVE_POPUP.with(|cell| {
                if let Some(inst) = cell.borrow_mut().as_mut()
                    && inst.tab != new_tab
                {
                    inst.tab = new_tab;
                    inst.scroll_index = 0;
                    inst.hovered_idx = None;
                    rebuild_geometry_if_needed(inst);
                    render_popup(inst);
                }
            });
        }
        HitTarget::ToggleAutostart => {
            ACTIVE_POPUP.with(|cell| {
                if let Some(inst) = cell.borrow_mut().as_mut() {
                    let desired = !inst.autostart;
                    if set_autostart_enabled(desired, None).is_ok() {
                        inst.autostart = desired;
                        render_popup(inst);
                    }
                }
            });
        }
        HitTarget::ToggleMonitor(short_id) => {
            let _ = monitor_toggle(&ToggleMonitorOptions {
                selector: short_id,
                placement: None,
                mode: None,
                make_primary_on_enable: false,
                fallback_primary_on_disable: None,
                dry_run: false,
            });
            refresh_open_popup_topology();
        }
        HitTarget::ToggleHdr(short_id) => {
            let _ = monitor_set_hdr(&short_id, HdrAction::Toggle, false);
            refresh_open_popup_topology();
        }
        HitTarget::MakePrimary(short_id) => {
            let cfg = ACTIVE_POPUP
                .with(|cell| cell.borrow().as_ref().map(|p| p.cfg.clone()))
                .unwrap_or_default();
            let snapshot = capture_display_snapshot(Some(&cfg)).ok();
            let old_bounds = snapshot
                .as_ref()
                .and_then(|s| PrimaryScreenBounds::from_topology(&s.topology));

            if let Ok(label) = monitor_set_primary(&short_id, false) {
                if cfg.settings.notifications
                    && let (Some(snap), Some(bounds)) = (snapshot, old_bounds)
                {
                    show_undo_safety_pill(bounds, label, snap, cfg.settings.language.resolve());
                }
                refresh_open_popup_topology();
            }
        }
    }
}

fn refresh_open_popup_topology() {
    ACTIVE_POPUP.with(|cell| {
        if let Some(inst) = cell.borrow_mut().as_mut() {
            if let Ok(topo) = list_topology() {
                inst.topology = topo;
            }
            rebuild_geometry_if_needed(inst);
            render_popup(inst);
        }
    });
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE => {
            let state = (wparam.0 & 0xFFFF) as u16;
            if u32::from(state) == WA_INACTIVE {
                close_tray_popup();
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                close_tray_popup();
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SETCURSOR => {
            let is_interactive = ACTIVE_POPUP.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .is_some_and(|p| p.hovered_idx.is_some())
            });
            unsafe {
                let cur_id = if is_interactive { IDC_HAND } else { IDC_ARROW };
                if let Ok(cur) = LoadCursorW(None, cur_id) {
                    let _ = SetCursor(Some(cur));
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_MOUSEMOVE => {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt).is_ok() } {
                ACTIVE_POPUP.with(|cell| {
                    if let Some(inst) = cell.borrow_mut().as_mut() {
                        let lx = (pt.x - inst.win_x) as f32;
                        let ly = (pt.y - inst.win_y) as f32;
                        let hit = hit_test(&inst.hit_zones, lx, ly);
                        if hit != inst.hovered_idx {
                            inst.hovered_idx = hit;
                            render_popup(inst);
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            ACTIVE_POPUP.with(|cell| {
                if let Some(inst) = cell.borrow_mut().as_mut() {
                    let total = item_count_for_tab(&inst.cfg, &inst.topology, inst.tab);
                    if total > MAX_VISIBLE_ROWS {
                        let max_scroll = total - MAX_VISIBLE_ROWS;
                        let new_idx = if delta < 0 {
                            (inst.scroll_index + 1).min(max_scroll)
                        } else {
                            inst.scroll_index.saturating_sub(1)
                        };
                        if new_idx != inst.scroll_index {
                            inst.scroll_index = new_idx;
                            render_popup(inst);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let mut pt = POINT::default();
            let clicked_target = if unsafe { GetCursorPos(&mut pt).is_ok() } {
                ACTIVE_POPUP.with(|cell| {
                    let borrow = cell.borrow();
                    let inst = borrow.as_ref()?;
                    let lx = (pt.x - inst.win_x) as f32;
                    let ly = (pt.y - inst.win_y) as f32;
                    let idx = hit_test(&inst.hit_zones, lx, ly)?;
                    Some(inst.hit_zones[idx].target.clone())
                })
            } else {
                None
            };
            if let Some(target) = clicked_target {
                handle_click_target(target);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
