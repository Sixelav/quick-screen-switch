use crate::error::{QssError, Result};
use crate::model::{MonitorInfo, Position, Resolution, Topology};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Root TOML configuration file stored at `%APPDATA%\quick-screen-switch\config.toml`.
/// Shared between `qss-cli` (Step 1) and the upcoming `qss-gui` + System Tray agent (Step 2).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub presets: BTreeMap<String, Preset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    /// Optional global hotkey binding (e.g. `"Ctrl+Alt+F1"`) used by the Step 2 System Tray daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,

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

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<Resolution>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_hz: Option<u32>,
}

impl PresetMonitor {
    pub fn label(&self) -> String {
        match &self.name {
            Some(n) if !n.is_empty() => format!("{n} ({})", self.id),
            _ => self.id.clone(),
        }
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
    pub fn from_topology(
        topology: &Topology,
        description: Option<String>,
        hotkey: Option<String>,
    ) -> Self {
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
                resolution: m.is_active.then(|| m.effective_resolution()).flatten(),
                refresh_hz: m.is_active.then(|| m.effective_refresh_hz()).flatten(),
            })
            .collect();

        Self {
            description,
            hotkey,
            monitors,
        }
    }

    /// Checks whether the live `Topology` currently matches this preset's active/disabled states,
    /// primary display, positions, and resolutions (used by `qss preset cycle`).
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
            }
        }
        true
    }
}

pub fn default_config_path() -> Result<PathBuf> {
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .map(|base| base.join("quick-screen-switch").join("config.toml"))
        .ok_or(QssError::ConfigDirUnavailable)
}

impl AppConfig {
    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|source| QssError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        toml::from_str(&raw).map_err(|source| QssError::TomlParse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })
    }

    pub fn load_default() -> Result<(Self, PathBuf)> {
        let path = default_config_path()?;
        let cfg = Self::load_from(&path)?;
        Ok((cfg, path))
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| QssError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let content = toml::to_string_pretty(self).map_err(Box::new)?;
        fs::write(path, content).map_err(|source| QssError::Io {
            path: path.to_path_buf(),
            source,
        })
    }
}
