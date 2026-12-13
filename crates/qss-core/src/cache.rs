use crate::fs_atomic::{StorageLockGuard, atomic_write_str, read_bounded_utf8};
use crate::model::{DisplayMode, MonitorInfo, Resolution, Topology};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

const MAX_CACHE_BYTES: u64 = 4 * 1024 * 1024;

/// Persistent hardware capability cache stored at `%LOCALAPPDATA%\quick-screen-switch\known_monitors.json`.
/// Ensures that monitors placed in standby (disabled / detached from GDI) retain their full
/// resolution list, refresh rates, HDR capability, and DPI scale range for offline preset editing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MonitorCapabilityCache {
    pub monitors: BTreeMap<String, CachedMonitorEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedMonitorEntry {
    pub short_id: String,
    pub device_path: String,
    pub friendly_name: String,
    pub output_technology: String,
    pub preferred_resolution: Option<Resolution>,
    pub preferred_refresh_hz: Option<u32>,
    pub supported_modes: Vec<DisplayMode>,
    pub hdr_supported: bool,
    pub recommended_scale_percent: u32,
    pub supported_scales: Vec<u32>,
}

pub fn cache_file_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .map(|base| base.join("quick-screen-switch").join("known_monitors.json"))
}

pub fn load_capability_cache() -> MonitorCapabilityCache {
    let Some(path) = cache_file_path() else {
        return MonitorCapabilityCache::default();
    };
    let _lock = StorageLockGuard::acquire(1_500);
    read_bounded_utf8(&path, MAX_CACHE_BYTES)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_capability_cache(cache: &MonitorCapabilityCache) {
    let Some(path) = cache_file_path() else {
        return;
    };
    if let Ok(json) = serde_json::to_string_pretty(cache) {
        let _ = atomic_write_str(&path, &json);
    }
}

/// Synchronizes a freshly queried `Topology` with `known_monitors.json`:
/// 1. Records capabilities observed on active monitors into the cache.
/// 2. Hydrates currently-disabled monitors (which lack GDI mode lists while detached) from the cache,
///    or synthesizes sensible fallback modes from EDID preferred mode if never seen active before.
pub fn sync_topology_with_cache(topology: &mut Topology) {
    let mut cache = load_capability_cache();
    let mut dirty = false;

    for mon in &mut topology.monitors {
        let key = if !mon.id.device_path.is_empty() {
            mon.id.device_path.clone()
        } else {
            mon.id.short_id()
        };

        if let Some(existing) = cache.monitors.get_mut(&key) {
            if !mon.friendly_name.is_empty()
                && mon.friendly_name != "Generic Display"
                && existing.friendly_name != mon.friendly_name
            {
                existing.friendly_name = mon.friendly_name.clone();
                dirty = true;
            }
            if mon.preferred_resolution.is_some()
                && existing.preferred_resolution != mon.preferred_resolution
            {
                existing.preferred_resolution = mon.preferred_resolution;
                existing.preferred_refresh_hz = mon.preferred_refresh_hz;
                dirty = true;
            }
            if !mon.supported_modes.is_empty()
                && mon.supported_modes.len() >= existing.supported_modes.len()
                && existing.supported_modes != mon.supported_modes
            {
                existing.supported_modes = mon.supported_modes.clone();
                dirty = true;
            }
            if mon.hdr_supported && !existing.hdr_supported {
                existing.hdr_supported = true;
                dirty = true;
            }
            if mon.is_active
                && !mon.supported_scales.is_empty()
                && (existing.recommended_scale_percent != mon.recommended_scale_percent
                    || existing.supported_scales != mon.supported_scales)
            {
                existing.recommended_scale_percent = mon.recommended_scale_percent;
                existing.supported_scales = mon.supported_scales.clone();
                dirty = true;
            }

            if mon.supported_modes.is_empty() && !existing.supported_modes.is_empty() {
                mon.supported_modes = existing.supported_modes.clone();
            }
            if mon.preferred_resolution.is_none() {
                mon.preferred_resolution = existing.preferred_resolution;
                mon.preferred_refresh_hz = existing.preferred_refresh_hz;
            }
            if !mon.hdr_supported && existing.hdr_supported {
                mon.hdr_supported = true;
            }
            if !mon.is_active {
                if existing.recommended_scale_percent >= 100 {
                    mon.recommended_scale_percent = existing.recommended_scale_percent;
                    mon.scale_percent = existing.recommended_scale_percent;
                }
                if !existing.supported_scales.is_empty() {
                    mon.supported_scales = existing.supported_scales.clone();
                }
            }
        } else {
            cache.monitors.insert(
                key,
                CachedMonitorEntry {
                    short_id: mon.id.short_id(),
                    device_path: mon.id.device_path.clone(),
                    friendly_name: mon.friendly_name.clone(),
                    output_technology: mon.output_technology.clone(),
                    preferred_resolution: mon.preferred_resolution,
                    preferred_refresh_hz: mon.preferred_refresh_hz,
                    supported_modes: mon.supported_modes.clone(),
                    hdr_supported: mon.hdr_supported,
                    recommended_scale_percent: mon.recommended_scale_percent,
                    supported_scales: mon.supported_scales.clone(),
                },
            );
            dirty = true;
        }

        ensure_fallback_capabilities(mon);
    }

    if dirty {
        save_capability_cache(&cache);
    }
}

fn ensure_fallback_capabilities(mon: &mut MonitorInfo) {
    let pref = mon
        .preferred_resolution
        .or(mon.current_resolution)
        .unwrap_or(Resolution::new(1920, 1080));

    if mon.supported_modes.is_empty() {
        let mut fallback_modes = Vec::new();
        let pref_hz = mon.preferred_refresh_hz.unwrap_or(60);
        for &hz in &[pref_hz, 144, 120, 60] {
            if hz <= pref_hz
                && !fallback_modes.iter().any(|m: &DisplayMode| {
                    m.width == pref.width && m.height == pref.height && m.refresh_hz == hz
                })
            {
                fallback_modes.push(DisplayMode {
                    width: pref.width,
                    height: pref.height,
                    refresh_hz: hz,
                    bits_per_pixel: 32,
                });
            }
        }
        for &(w, h) in &[(3840, 2160), (2560, 1440), (1920, 1080)] {
            if w <= pref.width && h <= pref.height && (w != pref.width || h != pref.height) {
                for &hz in &[120, 60] {
                    if hz <= pref_hz {
                        fallback_modes.push(DisplayMode {
                            width: w,
                            height: h,
                            refresh_hz: hz,
                            bits_per_pixel: 32,
                        });
                    }
                }
            }
        }
        mon.supported_modes = fallback_modes;
    }

    if mon.supported_scales.is_empty() {
        let default_rec = if pref.width >= 3840 { 150 } else { 100 };
        if !mon.is_active && mon.recommended_scale_percent == 100 && default_rec != 100 {
            mon.recommended_scale_percent = default_rec;
            mon.scale_percent = default_rec;
        }
        mon.supported_scales = if pref.width >= 3840 {
            vec![100, 125, 150, 175, 200, 225, 250, 300]
        } else {
            vec![100, 125, 150, 175, 200]
        };
    }
}
