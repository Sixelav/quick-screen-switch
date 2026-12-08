use crate::error::{QssError, Result};
use crate::layout;
use crate::model::{ModeSpec, MonitorId, Placement, Position, Resolution, Topology};
use crate::preset::{AppConfig, Preset, default_config_path};
use crate::win32::ccd;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SavedRuntimeState {
    previous_primary: Option<MonitorId>,
    last_applied_preset: Option<String>,
}

fn state_file_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .map(|base| base.join("quick-screen-switch").join("state.json"))
}

fn load_saved_state() -> SavedRuntimeState {
    let Some(path) = state_file_path() else {
        return SavedRuntimeState::default();
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn update_saved_state(f: impl FnOnce(&mut SavedRuntimeState)) {
    let Some(path) = state_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut state = load_saved_state();
    f(&mut state);
    if let Ok(json) = serde_json::to_string_pretty(&state) {
        let _ = fs::write(path, json);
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
        return Err(QssError::MonitorNotFound(format!(
            "{} is currently disabled — use `qss monitor enable \"{}\" --primary` instead",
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

// ============================================================================
// Preset Operations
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

/// Captures the live hardware topology and saves it under `name` in `config.toml`.
pub fn preset_save(
    custom_path: Option<&Path>,
    name: &str,
    description: Option<String>,
    hotkey: Option<String>,
) -> Result<(PathBuf, Preset)> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(QssError::InvalidFormat {
            field: "preset name",
            value: name.to_string(),
            expected: "non-empty preset identifier (e.g. 'desk', 'gaming')",
        });
    }

    let topology = ccd::query_topology()?;
    let (mut cfg, path) = resolve_config(custom_path)?;

    // Preserve existing description/hotkey if overwriting and none was explicitly supplied
    let existing = cfg.presets.get(trimmed);
    let final_desc = description.or_else(|| existing.and_then(|p| p.description.clone()));
    let final_hotkey = hotkey.or_else(|| existing.and_then(|p| p.hotkey.clone()));

    let preset = Preset::from_topology(&topology, final_desc, final_hotkey);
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
) -> Result<Preset> {
    let (cfg, _) = resolve_config(custom_path)?;
    let preset = cfg
        .presets
        .get(name)
        .cloned()
        .ok_or_else(|| QssError::PresetNotFound(name.to_string()))?;

    let mut topology = ccd::query_topology()?;
    layout::stage_preset(&mut topology, name, &preset, allow_missing)?;
    ccd::apply_topology(&topology, dry_run)?;

    if !dry_run {
        update_saved_state(|s| s.last_applied_preset = Some(name.to_string()));
    }

    Ok(preset)
}

/// Cycles through `preset_names` in order: detects which preset in the list is currently active
/// (matching live topology first, falling back to `last_applied_preset`), and applies the next one.
pub fn preset_cycle(
    custom_path: Option<&Path>,
    preset_names: &[String],
    allow_missing: bool,
    dry_run: bool,
) -> Result<(String, Preset)> {
    if preset_names.is_empty() {
        return Err(QssError::InvalidFormat {
            field: "preset list",
            value: String::new(),
            expected: "at least two preset names to cycle through",
        });
    }

    let (cfg, _) = resolve_config(custom_path)?;
    for name in preset_names {
        if !cfg.presets.contains_key(name) {
            return Err(QssError::PresetNotFound(name.clone()));
        }
    }

    let live_topology = ccd::query_topology()?;
    let saved = load_saved_state();

    // 1. Check if live topology matches one of the presets in the cycle list
    let current_idx = preset_names
        .iter()
        .position(|name| {
            cfg.presets
                .get(name)
                .is_some_and(|p| p.matches_topology(&live_topology))
        })
        .or_else(|| {
            // 2. Fallback to last applied preset recorded in runtime state
            saved
                .last_applied_preset
                .as_ref()
                .and_then(|last| preset_names.iter().position(|n| n == last))
        });

    let next_idx = match current_idx {
        Some(idx) => (idx + 1) % preset_names.len(),
        None => 0,
    };

    let target_name = preset_names[next_idx].clone();
    let applied = preset_apply(custom_path, &target_name, allow_missing, dry_run)?;
    Ok((target_name, applied))
}

/// Deletes `name` from `config.toml`.
pub fn preset_delete(custom_path: Option<&Path>, name: &str) -> Result<PathBuf> {
    let (mut cfg, path) = resolve_config(custom_path)?;
    if cfg.presets.remove(name).is_none() {
        return Err(QssError::PresetNotFound(name.to_string()));
    }
    cfg.save_to(&path)?;
    Ok(path)
}
