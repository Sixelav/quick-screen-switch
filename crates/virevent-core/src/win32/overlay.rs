use crate::actions::{DisplaySnapshot, restore_display_snapshot};
use crate::i18n::Locale;
use crate::model::{Resolution, Topology};
use crate::win32::d2d::{D2dEngine, LayeredSurface, rect_f, rgba};
use std::cell::RefCell;
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetCursorPos, IDC_ARROW, IDC_HAND, LoadCursorW, MA_NOACTIVATE, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SW_SHOWNOACTIVATE, SetCursor, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

static IDENTIFY_GEN: AtomicU64 = AtomicU64::new(0);
static UNDO_GEN: AtomicU64 = AtomicU64::new(0);
static REGISTER_OVERLAY_CLASSES: Once = Once::new();

const OSD_CLASS_NAME: PCWSTR = w!("VireventDynamicIslandOsdWindow");
const UNDO_CLASS_NAME: PCWSTR = w!("VireventDynamicIslandUndoWindow");

/// Physical desktop rectangle and DPI percentage of the primary screen captured before a switch.
#[derive(Debug, Clone, Copy)]
pub struct PrimaryScreenBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_percent: u32,
}

impl PrimaryScreenBounds {
    pub fn from_topology(topology: &Topology) -> Option<Self> {
        let primary = topology.primary_monitor()?;
        let res = primary
            .desktop_resolution()
            .unwrap_or(Resolution::new(1920, 1080));
        Some(Self {
            x: primary.position.x,
            y: primary.position.y,
            width: res.width,
            height: res.height,
            scale_percent: primary.scale_percent.clamp(100, 300),
        })
    }
}

#[derive(Default)]
struct UndoMouseState {
    button_rect: RECT,
    win_screen_x: i32,
    win_screen_y: i32,
    hovered: bool,
    clicked: bool,
}

thread_local! {
    static UNDO_MOUSE: RefCell<UndoMouseState> = RefCell::new(UndoMouseState::default());
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn undo_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            let hovered = UNDO_MOUSE.with(|cell| cell.borrow().hovered);
            unsafe {
                let cursor_id = if hovered { IDC_HAND } else { IDC_ARROW };
                if let Ok(cur) = LoadCursorW(None, cursor_id) {
                    let _ = SetCursor(Some(cur));
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_MOUSEMOVE => {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt).is_ok() } {
                UNDO_MOUSE.with(|cell| {
                    let mut st = cell.borrow_mut();
                    let local_x = pt.x - st.win_screen_x;
                    let local_y = pt.y - st.win_screen_y;
                    st.hovered = local_x >= st.button_rect.left
                        && local_x <= st.button_rect.right
                        && local_y >= st.button_rect.top
                        && local_y <= st.button_rect.bottom;
                });
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt).is_ok() } {
                UNDO_MOUSE.with(|cell| {
                    let mut st = cell.borrow_mut();
                    let local_x = pt.x - st.win_screen_x;
                    let local_y = pt.y - st.win_screen_y;
                    let inside = local_x >= st.button_rect.left
                        && local_x <= st.button_rect.right
                        && local_y >= st.button_rect.top
                        && local_y <= st.button_rect.bottom;
                    if inside && msg == WM_LBUTTONDOWN {
                        st.clicked = true;
                    }
                });
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn ensure_overlay_classes_registered() {
    REGISTER_OVERLAY_CLASSES.call_once(|| unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();

        let osd_cls = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(osd_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: OSD_CLASS_NAME,
            ..Default::default()
        };
        let _ = RegisterClassW(&osd_cls);

        let undo_cls = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(undo_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: UNDO_CLASS_NAME,
            ..Default::default()
        };
        let _ = RegisterClassW(&undo_cls);
    });
}

/// Evaluates an Apple-style spring entrance (`0..550ms`) returning `(y_offset_px, alpha_factor)`.
fn evaluate_spring_envelope(elapsed_s: f32, total_s: f32, dpi: f32) -> (i32, u8) {
    let enter_alpha = if elapsed_s < 0.22 {
        (elapsed_s / 0.22).clamp(0.0, 1.0)
    } else {
        1.0
    };

    let enter_y = if elapsed_s < 0.55 {
        let t = (elapsed_s / 0.55).clamp(0.0, 1.0);
        // Damped spring overshoot matching `cubic-bezier(0.34, 1.56, 0.64, 1)`
        let decay = (-5.5 * t).exp();
        let wave = (t * std::f32::consts::PI * 1.45).cos();
        (18.0 * dpi * decay * wave).round() as i32
    } else {
        0
    };

    let fade_window = 0.28;
    let exit_alpha = if elapsed_s > total_s - fade_window {
        ((total_s - elapsed_s) / fade_window).clamp(0.0, 1.0)
    } else {
        1.0
    };

    let exit_y = if elapsed_s > total_s - fade_window {
        let rem = 1.0 - exit_alpha;
        (10.0 * dpi * rem).round() as i32
    } else {
        0
    };

    let alpha = ((enter_alpha * exit_alpha) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8;
    (enter_y + exit_y, alpha)
}

#[derive(Clone)]
struct OsdMonitorSpec {
    index: usize,
    name: String,
    subtitle: String,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
    dpi: f32,
}

struct ActiveOsdWindow {
    hwnd: HWND,
    surface: LayeredSurface,
    spec: OsdMonitorSpec,
    base_x: i32,
    base_y: i32,
}

/// Spawns 6.0-second click-through Apple Dynamic Island "Identify" pills on every active physical screen,
/// using the global hardware index (`1..=N`) so numbers match both the 2D canvas and the standby shelf.
pub fn show_identify_osd_pills(topology: &Topology, locale: Locale) {
    let s = locale.strings();
    let specs: Vec<OsdMonitorSpec> = topology
        .monitors
        .iter()
        .enumerate()
        .filter(|(_, m)| m.is_active)
        .map(|(idx, m)| {
            let res = m
                .desktop_resolution()
                .unwrap_or(Resolution::new(1920, 1080));
            let mut parts = vec![m.output_technology.clone()];
            if m.is_primary {
                parts.push(s.primary_badge.to_string());
            }
            let res_str = match m.effective_refresh_hz() {
                Some(hz) => format!("{}×{} @ {hz}Hz", res.width, res.height),
                None => format!("{}×{}", res.width, res.height),
            };
            parts.push(res_str);

            OsdMonitorSpec {
                index: idx + 1,
                name: if m.friendly_name.is_empty() {
                    m.id.short_id()
                } else {
                    m.friendly_name.clone()
                },
                subtitle: parts.join(" · "),
                mon_x: m.position.x,
                mon_y: m.position.y,
                mon_w: res.width as i32,
                mon_h: res.height as i32,
                dpi: (m.scale_percent.clamp(100, 300) as f32) / 100.0,
            }
        })
        .collect();

    if specs.is_empty() {
        return;
    }

    let token = IDENTIFY_GEN.fetch_add(1, Ordering::SeqCst) + 1;

    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        run_identify_osd_loop(specs, token);
        unsafe {
            CoUninitialize();
        }
    });
}

fn run_identify_osd_loop(specs: Vec<OsdMonitorSpec>, token: u64) {
    ensure_overlay_classes_registered();
    let Ok(d2d) = D2dEngine::new() else {
        return;
    };
    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let ex_style: WINDOW_EX_STYLE =
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;

    let mut windows: Vec<ActiveOsdWindow> = Vec::with_capacity(specs.len());

    for spec in specs {
        let dpi = spec.dpi;
        let Ok(title_fmt) = d2d.text_format(
            false,
            16.0 * dpi,
            600,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        ) else {
            continue;
        };
        let Ok(sub_fmt) = d2d.text_format(
            false,
            11.5 * dpi,
            500,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        ) else {
            continue;
        };

        let text_w = d2d
            .measure_text_width(&spec.name, &title_fmt)
            .max(d2d.measure_text_width(&spec.subtitle, &sub_fmt))
            .clamp(140.0 * dpi, 340.0 * dpi);

        let pad_shadow = (18.0 * dpi).ceil();
        let pill_h = (68.0 * dpi).ceil();
        let pill_w = ((14.0 + 48.0 + 14.0) * dpi + text_w + (16.0 + 42.0 + 18.0) * dpi).ceil();

        let surf_w = (pill_w + pad_shadow * 2.0) as i32;
        let surf_h = (pill_h + pad_shadow * 2.0) as i32;

        let Some(surface) = LayeredSurface::new(surf_w, surf_h) else {
            continue;
        };

        let base_x = spec.mon_x + (spec.mon_w - surf_w) / 2;
        let base_y = spec.mon_y + spec.mon_h - surf_h - (54.0 * dpi).round() as i32;

        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                OSD_CLASS_NAME,
                w!("Virevent Identify"),
                WS_POPUP,
                base_x,
                base_y,
                surf_w,
                surf_h,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
        };
        let Ok(hwnd) = hwnd else {
            continue;
        };
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }

        windows.push(ActiveOsdWindow {
            hwnd,
            surface,
            spec,
            base_x,
            base_y,
        });
    }

    let total_s = 6.0_f32;
    let started = Instant::now();

    while IDENTIFY_GEN.load(Ordering::SeqCst) == token {
        let elapsed = started.elapsed().as_secs_f32();
        if elapsed >= total_s {
            break;
        }
        let progress = (1.0 - elapsed / total_s).clamp(0.0, 1.0);
        let rem_secs = (total_s - elapsed).ceil().max(1.0) as u32;
        let badge_label = format!("{rem_secs}s");

        for w_item in &mut windows {
            let dpi = w_item.spec.dpi;
            let pad = (18.0 * dpi).ceil();
            let pill_rect = rect_f(
                pad,
                pad,
                w_item.surface.width as f32 - pad,
                w_item.surface.height as f32 - pad,
            );
            let pill_h = pill_rect.bottom - pill_rect.top;
            let pill_r = pill_h * 0.5;

            let _ = d2d.draw_on(&mut w_item.surface, |eng| {
                eng.draw_soft_shadow(pill_rect, pill_r, 13.0 * dpi, 0.50);
                // `#0B0B0D` at 95% alpha + subtle hairline border
                eng.fill_rounded_rect(pill_rect, pill_r, rgba(0x0B0B0D, 0.95));
                eng.stroke_rounded_rect(pill_rect, pill_r, 1.0 * dpi, rgba(0xFFFFFF, 0.16));

                // Left 48x48 circular countdown ring + bold number
                let ring_cx = pill_rect.left + 14.0 * dpi + 24.0 * dpi;
                let ring_cy = (pill_rect.top + pill_rect.bottom) * 0.5;
                let ring_r = 21.0 * dpi;
                eng.draw_progress_ring(
                    ring_cx,
                    ring_cy,
                    ring_r,
                    2.6 * dpi,
                    progress,
                    rgba(0xFFFFFF, 0.12),
                    rgba(0x4DA3FF, 1.0),
                );

                if let Ok(num_fmt) = eng.text_format(
                    true,
                    20.0 * dpi,
                    700,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                ) {
                    let num_str = w_item.spec.index.to_string();
                    eng.draw_text(
                        &num_str,
                        &num_fmt,
                        rect_f(
                            ring_cx - 22.0 * dpi,
                            ring_cy - 22.0 * dpi,
                            ring_cx + 22.0 * dpi,
                            ring_cy + 22.0 * dpi,
                        ),
                        rgba(0xF5F5F7, 1.0),
                    );
                }

                // Right `6s` countdown badge
                let badge_w = 38.0 * dpi;
                let badge_h = 24.0 * dpi;
                let badge_right = pill_rect.right - 16.0 * dpi;
                let badge_left = badge_right - badge_w;
                let badge_top = ring_cy - badge_h * 0.5;
                let badge_rect = rect_f(badge_left, badge_top, badge_right, badge_top + badge_h);
                eng.fill_rounded_rect(badge_rect, badge_h * 0.5, rgba(0x132B47, 1.0));
                if let Ok(badge_fmt) = eng.text_format(
                    true,
                    11.0 * dpi,
                    700,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                ) {
                    eng.draw_text(&badge_label, &badge_fmt, badge_rect, rgba(0x4DA3FF, 1.0));
                }

                // Center EDID name + subtitle
                let text_left = ring_cx + 24.0 * dpi + 14.0 * dpi;
                let text_right = badge_left - 12.0 * dpi;
                if let Ok(title_fmt) = eng.text_format(
                    false,
                    16.0 * dpi,
                    600,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                ) {
                    eng.draw_text(
                        &w_item.spec.name,
                        &title_fmt,
                        rect_f(
                            text_left,
                            pill_rect.top + 11.0 * dpi,
                            text_right,
                            ring_cy + 1.0 * dpi,
                        ),
                        rgba(0xF5F5F7, 1.0),
                    );
                }
                if let Ok(sub_fmt) = eng.text_format(
                    false,
                    11.5 * dpi,
                    500,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                ) {
                    eng.draw_text(
                        &w_item.spec.subtitle,
                        &sub_fmt,
                        rect_f(
                            text_left,
                            ring_cy + 1.0 * dpi,
                            text_right,
                            pill_rect.bottom - 11.0 * dpi,
                        ),
                        rgba(0xAEAEB2, 1.0),
                    );
                }

                Ok(())
            });

            let (y_off, alpha) = evaluate_spring_envelope(elapsed, total_s, dpi);
            w_item
                .surface
                .present(w_item.hwnd, w_item.base_x, w_item.base_y + y_off, alpha);
        }

        pump_thread_messages();
        std::thread::sleep(Duration::from_millis(16));
    }

    for w_item in windows {
        unsafe {
            let _ = DestroyWindow(w_item.hwnd);
        }
    }
}

/// Spawns an 8.0-second clickable Apple Dynamic Island "Undo / Annuler" safety pill centered
/// near the bottom of `old_primary` whenever a System Tray switch moves `★ Primary` elsewhere.
pub fn show_undo_safety_pill(
    old_primary: PrimaryScreenBounds,
    target_preset_name: String,
    snapshot: DisplaySnapshot,
    locale: Locale,
) {
    let token = UNDO_GEN.fetch_add(1, Ordering::SeqCst) + 1;

    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        run_undo_safety_loop(old_primary, target_preset_name, snapshot, locale, token);
        unsafe {
            CoUninitialize();
        }
    });
}

fn run_undo_safety_loop(
    bounds: PrimaryScreenBounds,
    target_preset_name: String,
    snapshot: DisplaySnapshot,
    locale: Locale,
    token: u64,
) {
    ensure_overlay_classes_registered();
    let Ok(d2d) = D2dEngine::new() else {
        return;
    };

    let s = locale.strings();
    let dpi = (bounds.scale_percent.clamp(100, 300) as f32) / 100.0;
    let title_text = format!("{}{target_preset_name}", s.undo_pill_title_prefix);
    let sub_text = s.undo_pill_subtitle;
    let btn_text = s.undo_pill_btn;

    let Ok(title_fmt) = d2d.text_format(
        false,
        13.5 * dpi,
        600,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    ) else {
        return;
    };
    let Ok(sub_fmt) = d2d.text_format(
        false,
        11.0 * dpi,
        400,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    ) else {
        return;
    };
    let Ok(btn_fmt) = d2d.text_format(
        false,
        12.0 * dpi,
        600,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    ) else {
        return;
    };

    let text_w = d2d
        .measure_text_width(&title_text, &title_fmt)
        .max(d2d.measure_text_width(sub_text, &sub_fmt))
        .clamp(160.0 * dpi, 320.0 * dpi);
    let btn_w = (d2d.measure_text_width(btn_text, &btn_fmt) + 32.0 * dpi).max(76.0 * dpi);
    let btn_h = 32.0 * dpi;

    let pad = (18.0 * dpi).ceil();
    let pill_h = (56.0 * dpi).ceil();
    let pill_w = ((12.0 + 36.0 + 13.0) * dpi + text_w + 14.0 * dpi + btn_w + 10.0 * dpi).ceil();

    let surf_w = (pill_w + pad * 2.0) as i32;
    let surf_h = (pill_h + pad * 2.0) as i32;

    let Some(mut surface) = LayeredSurface::new(surf_w, surf_h) else {
        return;
    };

    let base_x = bounds.x + (bounds.width as i32 - surf_w) / 2;
    let base_y = bounds.y + (bounds.height as i32) - surf_h - (54.0 * dpi).round() as i32;

    let pill_rect = rect_f(pad, pad, surf_w as f32 - pad, surf_h as f32 - pad);
    let cy = (pill_rect.top + pill_rect.bottom) * 0.5;
    let btn_right = pill_rect.right - 10.0 * dpi;
    let btn_left = btn_right - btn_w;
    let btn_top = cy - btn_h * 0.5;
    let btn_rect_f = rect_f(btn_left, btn_top, btn_right, btn_top + btn_h);

    UNDO_MOUSE.with(|cell| {
        *cell.borrow_mut() = UndoMouseState {
            button_rect: RECT {
                left: btn_rect_f.left as i32,
                top: btn_rect_f.top as i32,
                right: btn_rect_f.right as i32,
                bottom: btn_rect_f.bottom as i32,
            },
            win_screen_x: base_x,
            win_screen_y: base_y,
            hovered: false,
            clicked: false,
        };
    });

    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let ex_style: WINDOW_EX_STYLE =
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            ex_style,
            UNDO_CLASS_NAME,
            w!("Virevent Safety Undo"),
            WS_POPUP,
            base_x,
            base_y,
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

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    let total_s = 8.0_f32;
    let started = Instant::now();
    let mut should_restore = false;

    while UNDO_GEN.load(Ordering::SeqCst) == token {
        pump_thread_messages();

        let (hovered, clicked) = UNDO_MOUSE.with(|cell| {
            let st = cell.borrow();
            (st.hovered, st.clicked)
        });
        if clicked {
            should_restore = true;
            break;
        }

        let elapsed = started.elapsed().as_secs_f32();
        if elapsed >= total_s {
            break;
        }
        let progress = (1.0 - elapsed / total_s).clamp(0.0, 1.0);
        let rem_secs = (total_s - elapsed).ceil().max(1.0) as u32;
        let rem_str = rem_secs.to_string();

        let (y_off, alpha) = evaluate_spring_envelope(elapsed, total_s, dpi);
        let cur_y = base_y + y_off;
        UNDO_MOUSE.with(|cell| {
            cell.borrow_mut().win_screen_y = cur_y;
        });

        let pill_r = (pill_rect.bottom - pill_rect.top) * 0.5;
        let _ = d2d.draw_on(&mut surface, |eng| {
            eng.draw_soft_shadow(pill_rect, pill_r, 13.0 * dpi, 0.52);
            eng.fill_rounded_rect(pill_rect, pill_r, rgba(0x0B0B0D, 0.95));
            eng.stroke_rounded_rect(pill_rect, pill_r, 1.0 * dpi, rgba(0xFFFFFF, 0.16));

            // Left 36x36 amber draining ring
            let ring_cx = pill_rect.left + 12.0 * dpi + 18.0 * dpi;
            let ring_r = 15.5 * dpi;
            eng.draw_progress_ring(
                ring_cx,
                cy,
                ring_r,
                2.5 * dpi,
                progress,
                rgba(0xFFFFFF, 0.12),
                rgba(0xFBBF24, 1.0),
            );

            if let Ok(num_fmt) = eng.text_format(
                true,
                12.0 * dpi,
                700,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            ) {
                eng.draw_text(
                    &rem_str,
                    &num_fmt,
                    rect_f(
                        ring_cx - 16.0 * dpi,
                        cy - 16.0 * dpi,
                        ring_cx + 16.0 * dpi,
                        cy + 16.0 * dpi,
                    ),
                    rgba(0xFBBF24, 1.0),
                );
            }

            // Center title + subtitle
            let text_left = ring_cx + 18.0 * dpi + 13.0 * dpi;
            let text_right = btn_left - 12.0 * dpi;
            eng.draw_text(
                &title_text,
                &title_fmt,
                rect_f(
                    text_left,
                    pill_rect.top + 8.0 * dpi,
                    text_right,
                    cy + 1.0 * dpi,
                ),
                rgba(0xF5F5F7, 1.0),
            );
            eng.draw_text(
                sub_text,
                &sub_fmt,
                rect_f(
                    text_left,
                    cy + 1.0 * dpi,
                    text_right,
                    pill_rect.bottom - 8.0 * dpi,
                ),
                rgba(0xAEAEB2, 1.0),
            );

            // Right clickable `Annuler` / `Undo` Apple Blue pill button
            let btn_color = if hovered {
                rgba(0x147CE5, 1.0)
            } else {
                rgba(0x0066CC, 1.0)
            };
            eng.fill_rounded_rect(btn_rect_f, btn_h * 0.5, btn_color);
            eng.draw_text(btn_text, &btn_fmt, btn_rect_f, rgba(0xFFFFFF, 1.0));

            Ok(())
        });

        surface.present(hwnd, base_x, cur_y, alpha);
        std::thread::sleep(Duration::from_millis(16));
    }

    unsafe {
        let _ = DestroyWindow(hwnd);
    }

    if should_restore {
        let _ = restore_display_snapshot(&snapshot);
    }
}

fn pump_thread_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
