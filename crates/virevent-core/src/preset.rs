use crate::error::{Result, VireventError};
use crate::fs_atomic::{StorageLockGuard, atomic_write_str, read_bounded_utf8};
use crate::i18n::{LanguagePref, ThemePref};
use crate::ipc::notify_tray_reload;
use crate::model::{DisplayOrientation, MonitorInfo, Position, Resolution, Topology};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Maximum accepted `.toml` configuration / import file size (2 MiB).
pub const MAX_TOML_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum number of presets allowed in a single configuration file.
pub const MAX_PRESETS_COUNT: usize = 256;
/// Maximum number of monitor entries allowed in a single preset.
pub const MAX_MONITORS_PER_PRESET: usize = 32;
/// Maximum UTF-8 byte length of a preset name, monitor name, or hotkey string.
pub const MAX_LABEL_LEN: usize = 256;
/// Maximum UTF-8 byte length of a Windows EDID device path.
pub const MAX_DEVICE_PATH_LEN: usize = 1024;

fn default_true() -> bool {
    true
}

/// Global application settings stored under `[settings]` in `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub language: LanguagePref,

    #[serde(default)]
    pub theme: ThemePref,

    /// Enables the 8-second floating Undo pill when switching primary display from the System Tray.
    #[serde(default = "default_true")]
    pub notifications: bool,

    /// Optional global shortcut to cycle across presets marked `in_cycle = true` (e.g. `"Ctrl+Alt+Tab"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle_hotkey: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: LanguagePref::Auto,
            theme: ThemePref::Auto,
            notifications: true,
            cycle_hotkey: None,
        }
    }
}

/// Root TOML configuration file stored at `%APPDATA%\virevent\config.toml`.
/// Shared between `virevent-cli`, `virevent-tray`, and `virevent-gui`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub settings: AppSettings,

    #[serde(default)]
    pub presets: BTreeMap<String, Preset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    /// Optional global hotkey binding (e.g. `"Ctrl+Alt+1"`) registered by `virevent-tray`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,

    /// Whether this preset participates in the global quick-cycle shortcut.
    #[serde(default)]
    pub in_cycle: bool,

    pub monitors: Vec<PresetMonitor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetMonitor {
    /// Human-readable EDID short ID (e.g. `"SAM-75CB#0"`).
    pub id: String,

    /// Friendly EDID monitor name for readability (e.g. `"Odyssey G60SD"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// Full Windows EDID device path for disambiguating identical monitor models on different ports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_path: Option<String>,

    pub enabled: bool,

    #[serde(default)]
    pub primary: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,

    /// Canonical (unrotated) panel resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<Resolution>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_hz: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_percent: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<DisplayOrientation>,

    /// If duplicating another monitor in this preset, holds the target master monitor's `id` (`short_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_of: Option<String>,
}

impl PresetMonitor {
    pub fn label(&self) -> String {
        match &self.name {
            Some(n) if !n.is_empty() => format!("{n} ({})", self.id),
            _ => self.id.clone(),
        }
    }

    pub fn effective_orientation(&self) -> DisplayOrientation {
        self.orientation.unwrap_or(DisplayOrientation::Landscape)
    }

    pub fn desktop_resolution(&self, fallback: Resolution) -> Resolution {
        let base = self.resolution.unwrap_or(fallback);
        self.effective_orientation().apply_to_resolution(base)
    }

    /// Checks whether this preset entry corresponds to a connected `MonitorInfo`.
    pub fn matches_live(&self, live: &MonitorInfo) -> bool {
        if let Some(ref dp) = self.device_path
            && !dp.is_empty()
            && !live.id.device_path.is_empty()
        {
            return dp.eq_ignore_ascii_case(&live.id.device_path);
        }
        if !self.id.is_empty() && live.id.short_id().eq_ignore_ascii_case(&self.id) {
            return true;
        }
        if let Some(ref name) = self.name
            && !name.is_empty()
            && self.id.is_empty()
        {
            return live.friendly_name.eq_ignore_ascii_case(name);
        }
        false
    }
}

impl Preset {
    /// Captures the exact current `Topology` (both active and disabled connected monitors) into a `Preset`.
    pub fn from_topology(topology: &Topology, hotkey: Option<String>) -> Self {
        let monitors = topology
            .monitors
            .iter()
            .map(|m| PresetMonitor {
                id: m.id.short_id(),
                name: (!m.friendly_name.is_empty()).then(|| m.friendly_name.clone()),
                device_path: (!m.id.device_path.is_empty()).then(|| m.id.device_path.clone()),
                enabled: m.is_active,
                primary: m.is_primary,
                position: m.is_active.then_some(m.position),
                resolution: m.effective_resolution(),
                refresh_hz: m.effective_refresh_hz(),
                hdr: m.hdr_supported.then_some(m.hdr_enabled),
                scale_percent: Some(m.scale_percent),
                orientation: (m.orientation != DisplayOrientation::Landscape)
                    .then_some(m.orientation),
                clone_of: m.clone_of.clone(),
            })
            .collect();

        Self {
            hotkey,
            in_cycle: false,
            monitors,
        }
    }

    /// Creates a blank preset where every connected monitor starts disabled in the bottom standby shelf
    /// with its native preferred resolution, refresh rate, and recommended DPI scale pre-populated.
    pub fn blank_from_topology(topology: &Topology) -> Self {
        let monitors = topology
            .monitors
            .iter()
            .map(|m| PresetMonitor {
                id: m.id.short_id(),
                name: (!m.friendly_name.is_empty()).then(|| m.friendly_name.clone()),
                device_path: (!m.id.device_path.is_empty()).then(|| m.id.device_path.clone()),
                enabled: false,
                primary: false,
                position: None,
                resolution: m.preferred_resolution.or(m.current_resolution),
                refresh_hz: m.preferred_refresh_hz.or(m.current_refresh_hz),
                hdr: m.hdr_supported.then_some(false),
                scale_percent: Some(m.recommended_scale_percent),
                orientation: None,
                clone_of: None,
            })
            .collect();

        Self {
            hotkey: None,
            in_cycle: false,
            monitors,
        }
    }

    /// Checks whether the live `Topology` currently matches this preset's active/disabled states,
    /// primary display, positions, resolutions, orientation, and HDR state.
    pub fn matches_topology(&self, topology: &Topology) -> bool {
        for entry in &self.monitors {
            let Some(live) = topology.monitors.iter().find(|m| entry.matches_live(m)) else {
                if entry.enabled {
                    return false;
                }
                continue;
            };

            if live.is_active != entry.enabled {
                return false;
            }
            if entry.enabled {
                if live.is_primary != entry.primary {
                    return false;
                }
                if let Some(pos) = entry.position
                    && live.position != pos
                {
                    return false;
                }
                if let Some(res) = entry.resolution
                    && live.current_resolution != Some(res)
                {
                    return false;
                }
                if entry.effective_orientation() != live.orientation {
                    return false;
                }
                if entry.clone_of != live.clone_of {
                    return false;
                }
                if let Some(hdr) = entry.hdr
                    && live.hdr_supported
                    && live.hdr_enabled != hdr
                {
                    return false;
                }
            }
        }
        true
    }
}

pub fn default_config_dir() -> Result<PathBuf> {
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .map(|base| base.join("virevent"))
        .ok_or(VireventError::ConfigDirUnavailable)
}

pub fn default_config_path() -> Result<PathBuf> {
    Ok(default_config_dir()?.join("config.toml"))
}

impl AppConfig {
    /// Validates structural bounds (preset count, monitor count, string lengths, resolution/scale sanity)
    /// to guard against malformed or adversarial TOML files.
    pub fn validate_limits(&self, source_path: &Path) -> Result<()> {
        if let Some(ref hk) = self.settings.cycle_hotkey
            && hk.len() > MAX_LABEL_LEN
        {
            return Err(VireventError::ConfigLimitExceeded {
                path: source_path.to_path_buf(),
                reason: format!(
                    "settings.cycle_hotkey exceeds maximum length ({MAX_LABEL_LEN} bytes)"
                ),
            });
        }

        if self.presets.len() > MAX_PRESETS_COUNT {
            return Err(VireventError::ConfigLimitExceeded {
                path: source_path.to_path_buf(),
                reason: format!(
                    "too many presets ({}; maximum allowed is {MAX_PRESETS_COUNT})",
                    self.presets.len()
                ),
            });
        }

        for (preset_name, preset) in &self.presets {
            if preset_name.trim().is_empty() || preset_name.len() > MAX_LABEL_LEN {
                return Err(VireventError::ConfigLimitExceeded {
                    path: source_path.to_path_buf(),
                    reason: format!(
                        "preset name length must be between 1 and {MAX_LABEL_LEN} bytes"
                    ),
                });
            }
            if let Some(ref hk) = preset.hotkey
                && hk.len() > MAX_LABEL_LEN
            {
                return Err(VireventError::ConfigLimitExceeded {
                    path: source_path.to_path_buf(),
                    reason: format!(
                        "hotkey in preset '{preset_name}' exceeds {MAX_LABEL_LEN} bytes"
                    ),
                });
            }
            if preset.monitors.len() > MAX_MONITORS_PER_PRESET {
                return Err(VireventError::ConfigLimitExceeded {
                    path: source_path.to_path_buf(),
                    reason: format!(
                        "preset '{preset_name}' contains {} monitors (maximum allowed is {MAX_MONITORS_PER_PRESET})",
                        preset.monitors.len()
                    ),
                });
            }

            for mon in &preset.monitors {
                if mon.id.len() > MAX_LABEL_LEN {
                    return Err(VireventError::ConfigLimitExceeded {
                        path: source_path.to_path_buf(),
                        reason: format!(
                            "monitor id in preset '{preset_name}' exceeds {MAX_LABEL_LEN} bytes"
                        ),
                    });
                }
                if let Some(ref name) = mon.name
                    && name.len() > MAX_LABEL_LEN
                {
                    return Err(VireventError::ConfigLimitExceeded {
                        path: source_path.to_path_buf(),
                        reason: format!(
                            "monitor name in preset '{preset_name}' exceeds {MAX_LABEL_LEN} bytes"
                        ),
                    });
                }
                if let Some(ref dp) = mon.device_path
                    && dp.len() > MAX_DEVICE_PATH_LEN
                {
                    return Err(VireventError::ConfigLimitExceeded {
                        path: source_path.to_path_buf(),
                        reason: format!(
                            "monitor device_path in preset '{preset_name}' exceeds {MAX_DEVICE_PATH_LEN} bytes"
                        ),
                    });
                }
                if let Some(ref clone_src) = mon.clone_of
                    && clone_src.len() > MAX_LABEL_LEN
                {
                    return Err(VireventError::ConfigLimitExceeded {
                        path: source_path.to_path_buf(),
                        reason: format!(
                            "monitor clone_of in preset '{preset_name}' exceeds {MAX_LABEL_LEN} bytes"
                        ),
                    });
                }
                if let Some(res) = mon.resolution
                    && (res.width == 0
                        || res.height == 0
                        || res.width > 32_768
                        || res.height > 32_768)
                {
                    return Err(VireventError::ConfigLimitExceeded {
                        path: source_path.to_path_buf(),
                        reason: format!(
                            "monitor resolution {}x{} in preset '{preset_name}' is out of valid bounds (1..=32768)",
                            res.width, res.height
                        ),
                    });
                }
                if let Some(scale) = mon.scale_percent
                    && !(100..=500).contains(&scale)
                {
                    return Err(VireventError::ConfigLimitExceeded {
                        path: source_path.to_path_buf(),
                        reason: format!(
                            "monitor scale_percent {scale}% in preset '{preset_name}' must be between 100 and 500"
                        ),
                    });
                }
            }
        }

        Ok(())
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        let _lock = StorageLockGuard::acquire(3_000);
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = read_bounded_utf8(path, MAX_TOML_FILE_BYTES)?;
        let cfg: Self = toml::from_str(&raw).map_err(|source| VireventError::TomlParse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        cfg.validate_limits(path)?;
        Ok(cfg)
    }

    pub fn load_default() -> Result<(Self, PathBuf)> {
        let path = default_config_path()?;
        let cfg = Self::load_from(&path)?;
        Ok((cfg, path))
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        self.validate_limits(path)?;
        let content = toml::to_string_pretty(self).map_err(Box::new)?;
        atomic_write_str(path, &content)?;
        notify_tray_reload();
        Ok(())
    }

    /// Ordered list of preset names participating in quick-cycle (`in_cycle == true`, or all presets if none flagged).
    pub fn cycle_preset_names(&self) -> Vec<String> {
        let flagged: Vec<String> = self
            .presets
            .iter()
            .filter(|(_, p)| p.in_cycle)
            .map(|(k, _)| k.clone())
            .collect();
        if flagged.len() >= 2 {
            flagged
        } else {
            self.presets.keys().cloned().collect()
        }
    }
}
