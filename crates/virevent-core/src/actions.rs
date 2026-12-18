use crate::error::{Result, VireventError};
use crate::fs_atomic::{StorageLockGuard, atomic_write_str, read_bounded_utf8};
use crate::import_export::{
    ImportMode, apply_import_to_config, export_config_to_file, export_single_preset_to_file,
    inspect_import_file,
};
use crate::layout;
use crate::model::{
    DisplayOrientation, ModeSpec, MonitorId, Placement, Position, Resolution, Topology,
};
use crate::preset::{AppConfig, Preset, default_config_path};
use crate::win32::ccd;
pub use crate::win32::ccd::ApplyReport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use windows::Win32::Foundation::LUID;

const MAX_STATE_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SavedRuntimeState {
    previous_primary: Option<MonitorId>,
    last_applied_preset: Option<String>,
}

/// Complete live hardware display snapshot (topology, primary `(0, 0)`, Hz, HDR, DPI scale, orientation, clone)
/// used by the 15-second GUI confirmation modal and the 8-second System Tray safety Undo pill.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplaySnapshot {
    pub topology: Topology,
    pub previous_preset_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdrAction {
    On,
    Off,
    Toggle,
}

impl FromStr for HdrAction {
    type Err = VireventError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "on" | "true" | "1" | "enable" => Ok(Self::On),
            "off" | "false" | "0" | "disable" => Ok(Self::Off),
            "toggle" => Ok(Self::Toggle),
            _ => Err(VireventError::InvalidFormat {
                field: "hdr action",
                value: s.to_string(),
                expected: "'on', 'off', or 'toggle'",
            }),
        }
    }
}

fn state_file_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .map(|base| base.join("virevent").join("state.json"))
}

fn load_saved_state() -> SavedRuntimeState {
    let Some(path) = state_file_path() else {
        return SavedRuntimeState::default();
    };
    let _lock = StorageLockGuard::acquire(1_500);
    read_bounded_utf8(&path, MAX_STATE_BYTES)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn update_saved_state(f: impl FnOnce(&mut SavedRuntimeState)) {
    let Some(path) = state_file_path() else {
        return;
    };
    let _lock = StorageLockGuard::acquire(1_500);
    let mut state = read_bounded_utf8(&path, MAX_STATE_BYTES)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    f(&mut state);
    if let Ok(json) = serde_json::to_string_pretty(&state) {
        let _ = atomic_write_str(&path, &json);
    }
}

fn resolve_config(custom_path: Option<&Path>) -> Result<(AppConfig, PathBuf)> {
    match custom_path {
        Some(p) => Ok((AppConfig::load_from(p)?, p.to_path_buf())),
        None => AppConfig::load_default(),
    }
}

/// Reads the current hardware display topology without making any system changes.
pub fn list_topology() -> Result<Topology> {
    ccd::query_topology()
}

/// Captures a full revert snapshot of the current Windows display setup.
pub fn capture_display_snapshot(cfg: Option<&AppConfig>) -> Result<DisplaySnapshot> {
    let topology = ccd::query_topology()?;
    let previous_preset_name = cfg.and_then(|c| {
        c.presets
            .iter()
            .find(|(_, p)| p.matches_topology(&topology))
            .map(|(name, _)| name.clone())
    });
    Ok(DisplaySnapshot {
        topology,
        previous_preset_name,
    })
}

/// Atomically restores a previously captured `DisplaySnapshot` (topology, Hz, HDR, DPI, rotation).
pub fn restore_display_snapshot(snapshot: &DisplaySnapshot) -> Result<ApplyReport> {
    let report = ccd::apply_topology(&snapshot.topology, false)?;
    if let Some(ref name) = snapshot.previous_preset_name {
        update_saved_state(|s| s.last_applied_preset = Some(name.clone()));
    }
    Ok(report)
}

/// Applies an in-memory `Preset` directly (used by GUI "Test on my screens" before saving).
pub fn apply_preset_direct(
    preset_name: &str,
    preset: &Preset,
    allow_missing: bool,
    dry_run: bool,
) -> Result<ApplyReport> {
    let mut topology = ccd::query_topology()?;
    layout::stage_preset(&mut topology, preset_name, preset, allow_missing)?;
    ccd::apply_topology(&topology, dry_run)
}

// ============================================================================
// Per-Monitor Operations
// ============================================================================

#[derive(Debug, Clone)]
pub struct EnableMonitorOptions {
    pub selector: String,
    pub placement: Option<Placement>,
    pub mode: Option<ModeSpec>,
    pub make_primary: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct EnableMonitorOutcome {
    pub monitor_label: String,
    pub was_already_active: bool,
    pub position: Position,
    pub is_primary: bool,
    pub saved_previous_primary: Option<String>,
}

pub fn monitor_enable(opts: &EnableMonitorOptions) -> Result<EnableMonitorOutcome> {
    let mut topology = ccd::query_topology()?;
    let target = topology.resolve_monitor(&opts.selector)?.clone();

    let mut saved_previous_primary = None;
    if opts.make_primary
        && let Some(curr_primary) = topology
            .monitors
            .iter()
            .find(|m| m.is_primary && m.ccd_key != target.ccd_key)
    {
        if !opts.dry_run {
            let prev_id = curr_primary.id.clone();
            update_saved_state(|s| s.previous_primary = Some(prev_id));
        }
        saved_previous_primary = Some(curr_primary.display_label());
    }

    let resolution = opts
        .mode
        .map(|m| m.resolution)
        .or(target.effective_resolution())
        .unwrap_or(Resolution::new(1920, 1080));
    let refresh_hz = opts.mode.and_then(|m| m.refresh_hz);
    let placement = opts.placement.unwrap_or(Placement::Right);
    let reposition_if_active = opts.placement.is_some();

    layout::enable_monitor(
        &mut topology,
        target.ccd_key,
        placement,
        resolution,
        refresh_hz,
        reposition_if_active,
    )?;

    if opts.make_primary {
        layout::set_primary(&mut topology, target.ccd_key)?;
    }

    ccd::apply_topology(&topology, opts.dry_run)?;

    let updated = topology.find_by_key(target.ccd_key).unwrap();
    Ok(EnableMonitorOutcome {
        monitor_label: target.display_label(),
        was_already_active: target.is_active,
        position: updated.position,
        is_primary: updated.is_primary,
        saved_previous_primary,
    })
}

#[derive(Debug, Clone)]
pub struct DisableMonitorOptions {
    pub selector: String,
    pub fallback_primary: Option<String>,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct DisableMonitorOutcome {
    pub monitor_label: String,
    pub was_already_disabled: bool,
    pub restored_primary_label: Option<String>,
}

pub fn monitor_disable(opts: &DisableMonitorOptions) -> Result<DisableMonitorOutcome> {
    let mut topology = ccd::query_topology()?;
    let target = topology.resolve_monitor(&opts.selector)?.clone();

    if !target.is_active {
        return Ok(DisableMonitorOutcome {
            monitor_label: target.display_label(),
            was_already_disabled: true,
            restored_primary_label: None,
        });
    }

    let explicit_fallback_id = match &opts.fallback_primary {
        Some(sel) => Some(topology.resolve_monitor(sel)?.id.clone()),
        None => None,
    };
    let saved = load_saved_state();
    let preferred_id = explicit_fallback_id
        .as_ref()
        .or(saved.previous_primary.as_ref());

    let fallback_key =
        layout::disable_and_restore_primary(&mut topology, target.ccd_key, preferred_id)?;
    let restored_primary_label = fallback_key
        .and_then(|k| topology.find_by_key(k))
        .map(|m| m.display_label());

    ccd::apply_topology(&topology, opts.dry_run)?;

    Ok(DisableMonitorOutcome {
        monitor_label: target.display_label(),
        was_already_disabled: false,
        restored_primary_label,
    })
}

#[derive(Debug, Clone)]
pub struct ToggleMonitorOptions {
    pub selector: String,
    pub placement: Option<Placement>,
    pub mode: Option<ModeSpec>,
    pub make_primary_on_enable: bool,
    pub fallback_primary_on_disable: Option<String>,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub enum ToggleMonitorOutcome {
    Enabled(EnableMonitorOutcome),
    Disabled(DisableMonitorOutcome),
}

pub fn monitor_toggle(opts: &ToggleMonitorOptions) -> Result<ToggleMonitorOutcome> {
    let topology = ccd::query_topology()?;
    let target = topology.resolve_monitor(&opts.selector)?;

    if target.is_active {
        let out = monitor_disable(&DisableMonitorOptions {
            selector: opts.selector.clone(),
            fallback_primary: opts.fallback_primary_on_disable.clone(),
            dry_run: opts.dry_run,
        })?;
        Ok(ToggleMonitorOutcome::Disabled(out))
    } else {
        let out = monitor_enable(&EnableMonitorOptions {
            selector: opts.selector.clone(),
            placement: opts.placement,
            mode: opts.mode,
            make_primary: opts.make_primary_on_enable,
            dry_run: opts.dry_run,
        })?;
        Ok(ToggleMonitorOutcome::Enabled(out))
    }
}

pub fn monitor_set_primary(selector: &str, dry_run: bool) -> Result<String> {
    let mut topology = ccd::query_topology()?;
    let target = topology.resolve_monitor(selector)?.clone();

    if !target.is_active {
        return Err(VireventError::MonitorNotFound(format!(
            "{} is currently disabled — use `virevent monitor enable \"{}\" --primary` instead",
            target.display_label(),
            target.id.short_id()
        )));
    }

    if let Some(curr_primary) = topology
        .monitors
        .iter()
        .find(|m| m.is_primary && m.ccd_key != target.ccd_key)
        && !dry_run
    {
        let prev_id = curr_primary.id.clone();
        update_saved_state(|s| s.previous_primary = Some(prev_id));
    }

    if !target.is_primary {
        layout::set_primary(&mut topology, target.ccd_key)?;
        ccd::apply_topology(&topology, dry_run)?;
    }

    Ok(target.display_label())
}

/// Enables, disables, or toggles HDR on an active HDR-capable display.
pub fn monitor_set_hdr(selector: &str, action: HdrAction, dry_run: bool) -> Result<(String, bool)> {
    let topology = ccd::query_topology()?;
    let target = topology.resolve_monitor(selector)?;

    if !target.hdr_supported {
        return Err(VireventError::HdrNotSupported(target.display_label()));
    }
    if !target.is_active {
        return Err(VireventError::MonitorNotFound(format!(
            "{} is currently disabled — enable it before toggling HDR",
            target.display_label()
        )));
    }

    let desired = match action {
        HdrAction::On => true,
        HdrAction::Off => false,
        HdrAction::Toggle => !target.hdr_enabled,
    };

    if !dry_run && desired != target.hdr_enabled {
        let adapter_id = LUID {
            LowPart: target.ccd_key.adapter_low,
            HighPart: target.ccd_key.adapter_high,
        };
        ccd::set_target_hdr_state(adapter_id, target.ccd_key.target_id, desired)?;
    }

    Ok((target.display_label(), desired))
}

/// Sets the per-monitor DPI scaling percentage (`100`..`500`) on an active display immediately.
pub fn monitor_set_scale(
    selector: &str,
    scale_percent: u32,
    dry_run: bool,
) -> Result<(String, u32)> {
    if !(100..=500).contains(&scale_percent) {
        return Err(VireventError::InvalidFormat {
            field: "scale percent",
            value: scale_percent.to_string(),
            expected: "percentage between 100 and 500 (e.g. 100, 125, 150, 200)",
        });
    }

    let topology = ccd::query_topology()?;
    let target = topology.resolve_monitor(selector)?;
    let Some(source_id) = target.ccd_source_id else {
        return Err(VireventError::MonitorNotFound(format!(
            "{} is currently disabled — enable it before changing DPI scale",
            target.display_label()
        )));
    };

    if !dry_run {
        let adapter_id = LUID {
            LowPart: target.ccd_key.adapter_low,
            HighPart: target.ccd_key.adapter_high,
        };
        ccd::set_source_dpi_scale(adapter_id, source_id, scale_percent)?;
    }

    Ok((target.display_label(), scale_percent))
}

/// Rotates an active display (`0°`, `90°`, `180°`, `270°`).
pub fn monitor_set_orientation(
    selector: &str,
    orientation: DisplayOrientation,
    dry_run: bool,
) -> Result<(String, DisplayOrientation)> {
    let mut topology = ccd::query_topology()?;
    let target = topology.resolve_monitor(selector)?.clone();
    if !target.is_active {
        return Err(VireventError::MonitorNotFound(format!(
            "{} is currently disabled — enable it before changing orientation",
            target.display_label()
        )));
    }

    if let Some(m) = topology.find_by_key_mut(target.ccd_key) {
        m.orientation = orientation;
    }
    ccd::apply_topology(&topology, dry_run)?;
    Ok((target.display_label(), orientation))
}

// ============================================================================
// Preset & Config Import/Export Operations
// ============================================================================

pub fn preset_config_path(custom_path: Option<&Path>) -> Result<PathBuf> {
    match custom_path {
        Some(p) => Ok(p.to_path_buf()),
        None => default_config_path(),
    }
}

pub fn preset_load_all(custom_path: Option<&Path>) -> Result<(AppConfig, PathBuf)> {
    resolve_config(custom_path)
}

/// Inserts or updates an arbitrary `Preset` under `name` (used by `virevent-gui`).
pub fn preset_upsert(
    custom_path: Option<&Path>,
    old_name_to_remove: Option<&str>,
    name: &str,
    preset: Preset,
) -> Result<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(VireventError::InvalidFormat {
            field: "preset name",
            value: name.to_string(),
            expected: "non-empty preset identifier",
        });
    }
    if !preset.monitors.iter().any(|m| m.enabled) {
        return Err(VireventError::NoActiveDisplays);
    }

    let (mut cfg, path) = resolve_config(custom_path)?;
    if let Some(old_name) = old_name_to_remove
        && old_name != trimmed
    {
        cfg.presets.remove(old_name);
    }
    cfg.presets.insert(trimmed.to_string(), preset);
    cfg.save_to(&path)?;
    Ok(path)
}

/// Captures the live hardware topology and saves it under `name` in `config.toml`.
pub fn preset_save(
    custom_path: Option<&Path>,
    name: &str,
    hotkey: Option<String>,
) -> Result<(PathBuf, Preset)> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(VireventError::InvalidFormat {
            field: "preset name",
            value: name.to_string(),
            expected: "non-empty preset identifier (e.g. 'desk', 'gaming')",
        });
    }

    let topology = ccd::query_topology()?;
    let (mut cfg, path) = resolve_config(custom_path)?;

    let existing = cfg.presets.get(trimmed);
    let final_hotkey = hotkey.or_else(|| existing.and_then(|p| p.hotkey.clone()));
    let existing_in_cycle = existing.is_some_and(|p| p.in_cycle);

    let mut preset = Preset::from_topology(&topology, final_hotkey);
    preset.in_cycle = existing_in_cycle;
    cfg.presets.insert(trimmed.to_string(), preset.clone());
    cfg.save_to(&path)?;

    update_saved_state(|s| s.last_applied_preset = Some(trimmed.to_string()));

    Ok((path, preset))
}

/// Applies the named preset from `config.toml` to the active Windows display configuration.
pub fn preset_apply(
    custom_path: Option<&Path>,
    name: &str,
    allow_missing: bool,
    dry_run: bool,
) -> Result<(Preset, ApplyReport)> {
    let (cfg, _) = resolve_config(custom_path)?;
    let preset = cfg
        .presets
        .get(name)
        .cloned()
        .ok_or_else(|| VireventError::PresetNotFound(name.to_string()))?;

    let mut topology = ccd::query_topology()?;
    layout::stage_preset(&mut topology, name, &preset, allow_missing)?;
    let report = ccd::apply_topology(&topology, dry_run)?;

    if !dry_run {
        update_saved_state(|s| s.last_applied_preset = Some(name.to_string()));
    }

    Ok((preset, report))
}

/// Cycles through `preset_names` in order (or if `preset_names` is empty, uses `cfg.cycle_preset_names()`).
pub fn preset_cycle(
    custom_path: Option<&Path>,
    preset_names: &[String],
    allow_missing: bool,
    dry_run: bool,
) -> Result<(String, Preset, ApplyReport)> {
    let (cfg, _) = resolve_config(custom_path)?;
    let effective_names: Vec<String> = if preset_names.is_empty() {
        cfg.cycle_preset_names()
    } else {
        preset_names.to_vec()
    };

    if effective_names.len() < 2 {
        return Err(VireventError::InvalidFormat {
            field: "preset list",
            value: effective_names.join(", "),
            expected: "at least two presets to cycle through",
        });
    }

    for name in &effective_names {
        if !cfg.presets.contains_key(name) {
            return Err(VireventError::PresetNotFound(name.clone()));
        }
    }

    let live_topology = ccd::query_topology()?;
    let saved = load_saved_state();

    let current_idx = effective_names
        .iter()
        .position(|name| {
            cfg.presets
                .get(name)
                .is_some_and(|p| p.matches_topology(&live_topology))
        })
        .or_else(|| {
            saved
                .last_applied_preset
                .as_ref()
                .and_then(|last| effective_names.iter().position(|n| n == last))
        });

    let next_idx = match current_idx {
        Some(idx) => (idx + 1) % effective_names.len(),
        None => 0,
    };

    let target_name = effective_names[next_idx].clone();
    let (applied, report) = preset_apply(custom_path, &target_name, allow_missing, dry_run)?;
    Ok((target_name, applied, report))
}

/// Deletes `name` from `config.toml`.
pub fn preset_delete(custom_path: Option<&Path>, name: &str) -> Result<PathBuf> {
    let (mut cfg, path) = resolve_config(custom_path)?;
    if cfg.presets.remove(name).is_none() {
        return Err(VireventError::PresetNotFound(name.to_string()));
    }
    cfg.save_to(&path)?;
    Ok(path)
}

/// Exports the full `AppConfig` (or a single named preset) to `dest_path`.
pub fn config_export(
    custom_path: Option<&Path>,
    dest_path: &Path,
    single_preset: Option<&str>,
) -> Result<()> {
    let (cfg, _) = resolve_config(custom_path)?;
    if let Some(name) = single_preset {
        let preset = cfg
            .presets
            .get(name)
            .ok_or_else(|| VireventError::PresetNotFound(name.to_string()))?;
        export_single_preset_to_file(name, preset, dest_path)
    } else {
        export_config_to_file(&cfg, dest_path)
    }
}

/// Imports presets from `source_path` into `config.toml` using `Merge` or `Replace` and optional ID remappings.
pub fn config_import(
    custom_path: Option<&Path>,
    source_path: &Path,
    mode: ImportMode,
    remap_table: &BTreeMap<String, String>,
) -> Result<(PathBuf, usize)> {
    let (mut cfg, cfg_path) = resolve_config(custom_path)?;
    let live_monitors = list_topology().map(|t| t.monitors).unwrap_or_default();
    let preview = inspect_import_file(source_path, &live_monitors)?;
    let imported_count = preview.imported_config.presets.len();
    apply_import_to_config(&mut cfg, &preview, mode, remap_table, &live_monitors);
    cfg.save_to(&cfg_path)?;
    Ok((cfg_path, imported_count))
}
