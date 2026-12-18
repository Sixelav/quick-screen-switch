pub mod actions;
pub mod cache;
pub mod error;
pub mod fs_atomic;
pub mod hotkey;
pub mod i18n;
pub mod import_export;
pub mod ipc;
pub mod layout;
pub mod model;
pub mod preset;
pub mod startup;
pub mod win32;

pub use actions::{
    ApplyReport, DisableMonitorOptions, DisableMonitorOutcome, DisplaySnapshot,
    EnableMonitorOptions, EnableMonitorOutcome, HdrAction, ToggleMonitorOptions,
    ToggleMonitorOutcome, apply_preset_direct, capture_display_snapshot, config_export,
    config_import, list_topology, monitor_disable, monitor_enable, monitor_set_hdr,
    monitor_set_orientation, monitor_set_primary, monitor_set_scale, monitor_toggle, preset_apply,
    preset_config_path, preset_cycle, preset_delete, preset_load_all, preset_save, preset_upsert,
    restore_display_snapshot,
};
pub use error::{Result, VireventError};
pub use hotkey::{HotkeySpec, find_hotkey_conflict, gpui_key_to_vk};
pub use i18n::{LanguagePref, Locale, Strings, ThemePref, detect_system_locale};
pub use import_export::{
    ImportMode, ImportPreview, UnmappedMonitor, apply_import_to_config, export_config_to_file,
    export_config_to_string, export_single_preset_to_file, inspect_import_file, inspect_import_str,
};
pub use ipc::{
    SingleInstanceGuard, TRAY_MESSAGE_WINDOW_CLASS, WM_VIREVENT_OPEN_EDITOR,
    WM_VIREVENT_RELOAD_CONFIG, focus_existing_gui_window, notify_tray_reload,
};
pub use layout::{
    CanvasRect, LiveDragPlacement, SnapAxis, SnapGuide, compute_live_drag_placement,
    dock_rect_to_cluster, finalize_canvas_rects, nudge_canvas_rect, snap_dragged_rect,
};
pub use model::{
    AdapterTargetKey, DisplayMode, DisplayOrientation, ModeSpec, MonitorId, MonitorInfo, Placement,
    Position, Resolution, STANDARD_DPI_SCALES, Topology,
};
pub use preset::{
    AppConfig, AppSettings, Preset, PresetMonitor, default_config_dir, default_config_path,
};
pub use startup::{
    is_autostart_enabled, is_system_dark_mode, resolve_gui_exe_path, resolve_tray_exe_path,
    set_autostart_enabled,
};
pub use win32::overlay::{PrimaryScreenBounds, show_identify_osd_pills, show_undo_safety_pill};
