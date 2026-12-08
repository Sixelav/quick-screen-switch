use crate::error::{QssError, Result};
use crate::model::{AdapterTargetKey, MonitorId, Placement, Position, Resolution, Topology};
use crate::preset::Preset;

struct DesktopBounds {
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
}

fn active_bounds(topology: &Topology, exclude: Option<AdapterTargetKey>) -> Option<DesktopBounds> {
    let mut bounds: Option<DesktopBounds> = None;

    for m in topology
        .monitors
        .iter()
        .filter(|m| m.is_active && Some(m.ccd_key) != exclude)
    {
        let res = m
            .effective_resolution()
            .unwrap_or(Resolution::new(1920, 1080));
        let left = m.position.x;
        let right = m.position.x + res.width as i32;
        let top = m.position.y;
        let bottom = m.position.y + res.height as i32;

        bounds = Some(match bounds {
            None => DesktopBounds {
                min_x: left,
                max_x: right,
                min_y: top,
                max_y: bottom,
            },
            Some(b) => DesktopBounds {
                min_x: b.min_x.min(left),
                max_x: b.max_x.max(right),
                min_y: b.min_y.min(top),
                max_y: b.max_y.max(bottom),
            },
        });
    }

    bounds
}

/// Enables (or repositions/resizes) `target` using `placement`, `resolution`, and optional `refresh_hz`.
/// Does not alter the primary monitor unless no other active monitor exists.
pub fn enable_monitor(
    topology: &mut Topology,
    target: AdapterTargetKey,
    placement: Placement,
    resolution: Resolution,
    refresh_hz: Option<u32>,
    reposition_if_active: bool,
) -> Result<Position> {
    let bounds = active_bounds(topology, Some(target));
    let other_active_exists = bounds.is_some();

    let computed_pos = match (bounds, placement) {
        (None, Placement::Exact(pos)) => pos,
        (None, _) => Position::new(0, 0),
        (Some(_), Placement::Exact(pos)) => pos,
        (Some(b), Placement::Right) => Position::new(b.max_x, 0),
        (Some(b), Placement::Left) => Position::new(b.min_x - resolution.width as i32, 0),
        (Some(b), Placement::Above) => Position::new(0, b.min_y - resolution.height as i32),
        (Some(b), Placement::Below) => Position::new(0, b.max_y),
    };

    let mon = topology
        .find_by_key_mut(target)
        .ok_or_else(|| QssError::MonitorNotFound(format!("{target:?}")))?;

    if !mon.is_active {
        mon.is_active = true;
        mon.position = computed_pos;
        mon.is_primary = !other_active_exists;
    } else if reposition_if_active {
        mon.position = computed_pos;
    }

    mon.current_resolution = Some(resolution);
    if let Some(hz) = refresh_hz {
        mon.current_refresh_hz = Some(hz);
    } else if mon.current_refresh_hz.is_none() {
        mon.current_refresh_hz = mon.best_refresh_for(resolution);
    }

    let final_pos = mon.position;
    if !other_active_exists && !final_pos.is_origin() {
        set_primary(topology, target)?;
        return Ok(Position::new(0, 0));
    }

    Ok(final_pos)
}

/// Sets `target` (which must be active) as the primary monitor by translating all active
/// monitors by `(-target.position.x, -target.position.y)` so `target` sits at `(0, 0)`.
pub fn set_primary(topology: &mut Topology, target: AdapterTargetKey) -> Result<()> {
    let target_pos = {
        let mon = topology
            .find_by_key(target)
            .ok_or_else(|| QssError::MonitorNotFound(format!("{target:?}")))?;
        if !mon.is_active {
            return Err(QssError::MonitorNotFound(format!(
                "{} is disabled and cannot be primary",
                mon.display_label()
            )));
        }
        mon.position
    };

    let offset_x = -target_pos.x;
    let offset_y = -target_pos.y;

    for mon in topology.monitors.iter_mut().filter(|m| m.is_active) {
        mon.position.x += offset_x;
        mon.position.y += offset_y;
        mon.is_primary = mon.ccd_key == target;
    }

    Ok(())
}

/// Disables `target`. If `target` was the primary monitor (or if after disabling no active monitor
/// sits at `(0, 0)`), selects a fallback active monitor (preferring `preferred_fallback`, otherwise
/// the monitor closest to the horizontal center of the remaining desktop) and shifts remaining
/// active monitors so the fallback primary sits at `(0, 0)`.
pub fn disable_and_restore_primary(
    topology: &mut Topology,
    target: AdapterTargetKey,
    preferred_fallback: Option<&MonitorId>,
) -> Result<Option<AdapterTargetKey>> {
    let was_primary = {
        let mon = topology
            .find_by_key(target)
            .ok_or_else(|| QssError::MonitorNotFound(format!("{target:?}")))?;
        mon.is_primary
    };

    let remaining_active_count = topology
        .monitors
        .iter()
        .filter(|m| m.is_active && m.ccd_key != target)
        .count();

    if remaining_active_count == 0 {
        return Err(QssError::NoFallbackPrimary);
    }

    let has_other_origin = topology
        .monitors
        .iter()
        .any(|m| m.is_active && m.ccd_key != target && m.position.is_origin());

    let mut chosen_fallback: Option<AdapterTargetKey> = None;

    if was_primary || !has_other_origin {
        // 1. Saved or explicitly requested fallback monitor ID
        if let Some(pref_id) = preferred_fallback {
            chosen_fallback = topology
                .monitors
                .iter()
                .find(|m| {
                    m.is_active
                        && m.ccd_key != target
                        && (m.id == *pref_id || m.id.short_id() == pref_id.short_id())
                })
                .map(|m| m.ccd_key);
        }

        // 2. Deterministic geometric fallback: monitor closest to the horizontal midpoint of remaining desktop
        if chosen_fallback.is_none() {
            let bounds =
                active_bounds(topology, Some(target)).ok_or(QssError::NoFallbackPrimary)?;
            let mid_x_twice = i64::from(bounds.min_x) + i64::from(bounds.max_x);

            chosen_fallback = topology
                .monitors
                .iter()
                .filter(|m| m.is_active && m.ccd_key != target)
                .min_by_key(|m| {
                    let w = m
                        .effective_resolution()
                        .map(|r| i64::from(r.width))
                        .unwrap_or(1920);
                    let mon_center_twice = 2 * i64::from(m.position.x) + w;
                    let center_dist = (mon_center_twice - mid_x_twice).abs();
                    let origin_dist = i64::from(m.position.x.abs()) + i64::from(m.position.y.abs());
                    (center_dist, origin_dist)
                })
                .map(|m| m.ccd_key);
        }

        let fallback_key = chosen_fallback.ok_or(QssError::NoFallbackPrimary)?;
        set_primary(topology, fallback_key)?;
    }

    if let Some(mon) = topology.find_by_key_mut(target) {
        mon.is_active = false;
        mon.is_primary = false;
        mon.position = Position::default();
    }

    Ok(chosen_fallback)
}

/// Applies a user-defined `Preset` onto a mutable `Topology`, validating physical presence
/// and ensuring at least one active monitor and a valid `(0, 0)` primary display.
pub fn stage_preset(
    topology: &mut Topology,
    preset_name: &str,
    preset: &Preset,
    allow_missing: bool,
) -> Result<()> {
    // Check that all enabled preset monitors are physically connected (unless `allow_missing`)
    for entry in &preset.monitors {
        let connected = topology.monitors.iter().any(|m| entry.matches_live(m));
        if !connected && entry.enabled && !allow_missing {
            return Err(QssError::PresetMonitorDisconnected {
                preset: preset_name.to_string(),
                monitor: entry.label(),
            });
        }
    }

    // Default unlisted connected monitors to disabled so the preset topology is deterministic
    let mut primary_candidate: Option<AdapterTargetKey> = None;
    let mut next_auto_x: i32 = 0;

    for mon in &mut topology.monitors {
        if let Some(entry) = preset.monitors.iter().find(|e| e.matches_live(mon)) {
            mon.is_active = entry.enabled;
            if entry.enabled {
                let res = entry
                    .resolution
                    .or(mon.current_resolution)
                    .or(mon.preferred_resolution)
                    .unwrap_or(Resolution::new(1920, 1080));
                mon.current_resolution = Some(res);

                if let Some(hz) = entry.refresh_hz {
                    mon.current_refresh_hz = Some(hz);
                } else if mon.current_refresh_hz.is_none() {
                    mon.current_refresh_hz = mon.best_refresh_for(res);
                }

                let pos = entry.position.unwrap_or_else(|| {
                    let p = Position::new(next_auto_x, 0);
                    next_auto_x += res.width as i32;
                    p
                });
                mon.position = pos;
                mon.is_primary = entry.primary;

                if entry.primary && primary_candidate.is_none() {
                    primary_candidate = Some(mon.ccd_key);
                }
            } else {
                mon.is_primary = false;
                mon.position = Position::default();
            }
        } else {
            mon.is_active = false;
            mon.is_primary = false;
            mon.position = Position::default();
        }
    }

    let active_monitors: Vec<AdapterTargetKey> = topology
        .monitors
        .iter()
        .filter(|m| m.is_active)
        .map(|m| m.ccd_key)
        .collect();

    if active_monitors.is_empty() {
        return Err(QssError::NoActiveDisplays);
    }

    // Ensure exactly one primary monitor sits at `(0, 0)`
    let primary_key = primary_candidate
        .or_else(|| {
            topology
                .monitors
                .iter()
                .find(|m| m.is_active && m.position.is_origin())
                .map(|m| m.ccd_key)
        })
        .unwrap_or(active_monitors[0]);

    set_primary(topology, primary_key)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MonitorInfo;
    use crate::preset::PresetMonitor;

    fn dummy_monitor(
        idx: u32,
        name: &str,
        width: u32,
        height: u32,
        active: bool,
        pos: (i32, i32),
    ) -> MonitorInfo {
        let res = Resolution::new(width, height);
        MonitorInfo {
            id: MonitorId {
                manufacturer_id: 0x1E6D,
                product_code_id: idx as u16,
                connector_instance: idx,
                device_path: format!("\\\\?\\DISPLAY#TEST{idx}"),
            },
            friendly_name: name.to_string(),
            gdi_device_name: active.then(|| format!("\\\\.\\DISPLAY{idx}")),
            output_technology: "DisplayPort".to_string(),
            is_active: active,
            is_primary: active && pos == (0, 0),
            position: Position::new(pos.0, pos.1),
            current_resolution: active.then_some(res),
            preferred_resolution: Some(res),
            current_refresh_hz: active.then_some(120),
            preferred_refresh_hz: Some(120),
            supported_modes: Vec::new(),
            ccd_key: AdapterTargetKey {
                adapter_low: 1,
                adapter_high: 0,
                target_id: idx,
            },
            ccd_source_id: active.then_some(idx),
        }
    }

    #[test]
    fn enable_primary_then_disable_restores_center_monitor_in_triple_setup() {
        let m_left = dummy_monitor(1, "Left 1440p", 2560, 1440, true, (-2560, 0));
        let m_center = dummy_monitor(2, "Center 1440p", 2560, 1440, true, (0, 0));
        let m_right = dummy_monitor(3, "Right 1440p", 2560, 1440, true, (2560, 0));
        let extra = dummy_monitor(4, "Extra Screen", 3840, 2160, false, (0, 0));

        let extra_key = extra.ccd_key;
        let mut topo = Topology {
            monitors: vec![m_left, m_center, m_right, extra],
        };

        let pos = enable_monitor(
            &mut topo,
            extra_key,
            Placement::Right,
            Resolution::new(3840, 2160),
            Some(144),
            false,
        )
        .unwrap();
        assert_eq!(pos, Position::new(5120, 0));
        set_primary(&mut topo, extra_key).unwrap();

        assert_eq!(topo.monitors[0].position, Position::new(-7680, 0));
        assert_eq!(topo.monitors[1].position, Position::new(-5120, 0));
        assert_eq!(topo.monitors[2].position, Position::new(-2560, 0));
        assert_eq!(topo.monitors[3].position, Position::new(0, 0));

        // Disable without saved state -> geometric center fallback restores Center 1440p to (0, 0)
        disable_and_restore_primary(&mut topo, extra_key, None).unwrap();

        assert!(!topo.monitors[3].is_active);
        assert!(topo.monitors[1].is_primary);
        assert_eq!(topo.monitors[0].position, Position::new(-2560, 0));
        assert_eq!(topo.monitors[1].position, Position::new(0, 0));
        assert_eq!(topo.monitors[2].position, Position::new(2560, 0));
    }

    #[test]
    fn stage_preset_normalizes_coordinates_and_disables_unlisted_monitors() {
        let m1 = dummy_monitor(1, "Monitor A", 2560, 1440, true, (0, 0));
        let m2 = dummy_monitor(2, "Monitor B", 1920, 1080, true, (2560, 0));
        let m3 = dummy_monitor(3, "Projector", 3840, 2160, false, (0, 0));

        let id1 = m1.id.short_id();
        let id3 = m3.id.short_id();

        let mut topo = Topology {
            monitors: vec![m1, m2, m3],
        };

        let preset = Preset {
            description: Some("Cinema".to_string()),
            hotkey: None,
            monitors: vec![
                PresetMonitor {
                    id: id1,
                    name: None,
                    device_path: None,
                    enabled: true,
                    primary: false,
                    position: Some(Position::new(0, 0)),
                    resolution: Some(Resolution::new(2560, 1440)),
                    refresh_hz: Some(120),
                },
                PresetMonitor {
                    id: id3,
                    name: None,
                    device_path: None,
                    enabled: true,
                    primary: true,
                    position: Some(Position::new(2560, 0)),
                    resolution: Some(Resolution::new(3840, 2160)),
                    refresh_hz: Some(144),
                },
            ],
        };

        stage_preset(&mut topo, "cinema", &preset, false).unwrap();

        // Monitor B unlisted -> disabled; Projector marked primary -> shifted to (0, 0), Monitor A shifted to (-2560, 0)
        assert!(topo.monitors[0].is_active && !topo.monitors[0].is_primary);
        assert_eq!(topo.monitors[0].position, Position::new(-2560, 0));
        assert!(!topo.monitors[1].is_active);
        assert!(topo.monitors[2].is_active && topo.monitors[2].is_primary);
        assert_eq!(topo.monitors[2].position, Position::new(0, 0));
        assert_eq!(topo.monitors[2].current_refresh_hz, Some(144));
    }
}
