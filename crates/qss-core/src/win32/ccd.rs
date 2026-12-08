use crate::error::{QssError, Result};
use crate::model::{AdapterTargetKey, MonitorId, MonitorInfo, Position, Resolution, Topology};
use crate::win32::gdi;
use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE, DISPLAYCONFIG_DEVICE_INFO_HEADER,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_0, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
    DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_SDI, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_PIXELFORMAT_32BPP,
    DISPLAYCONFIG_RATIONAL, DISPLAYCONFIG_ROTATION_IDENTITY, DISPLAYCONFIG_SCALING_IDENTITY,
    DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_PREFERRED_MODE, DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ALL_PATHS, QueryDisplayConfig,
    SDC_ALLOW_CHANGES, SDC_APPLY, SDC_SAVE_TO_DATABASE, SDC_USE_SUPPLIED_DISPLAY_CONFIG,
    SDC_VALIDATE, SetDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LUID, POINTL};

const PATH_ACTIVE_FLAG: u32 = 0x0000_0001; // DISPLAYCONFIG_PATH_ACTIVE
const PATH_MODE_IDX_INVALID: u32 = 0xFFFF_FFFF; // DISPLAYCONFIG_PATH_MODE_IDX_INVALID

fn utf16_slice_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn rational_to_hz(r: DISPLAYCONFIG_RATIONAL) -> Option<u32> {
    if r.Denominator == 0 || r.Numerator == 0 {
        None
    } else {
        let num = u64::from(r.Numerator);
        let den = u64::from(r.Denominator);
        Some((num + den / 2).div_euclid(den) as u32)
    }
}

fn format_output_tech(tech: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> String {
    match tech {
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI => "HDMI".to_string(),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL => "DisplayPort".to_string(),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED => "eDP".to_string(),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL => "USB-C DP".to_string(),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL => "Internal".to_string(),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI => "DVI".to_string(),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15 => "VGA".to_string(),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_SDI => "SDI".to_string(),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST => "Miracast".to_string(),
        other => format!("Tech({})", other.0),
    }
}

/// Queries raw `(paths, modes)` from Windows CCD using `QDC_ALL_PATHS`, retrying on `ERROR_INSUFFICIENT_BUFFER`.
fn query_raw_all_paths() -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    for _ in 0..3 {
        let mut num_paths: u32 = 0;
        let mut num_modes: u32 = 0;

        // SAFETY: Pointers to valid stack `u32` variables.
        let size_err =
            unsafe { GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut num_paths, &mut num_modes) };
        if size_err != ERROR_SUCCESS {
            return Err(QssError::from_win32(
                "GetDisplayConfigBufferSizes",
                size_err.0,
            ));
        }

        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); num_paths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); num_modes as usize];

        // SAFETY: Buffers are sized according to `GetDisplayConfigBufferSizes`.
        let query_err = unsafe {
            QueryDisplayConfig(
                QDC_ALL_PATHS,
                &mut num_paths,
                paths.as_mut_ptr(),
                &mut num_modes,
                modes.as_mut_ptr(),
                None,
            )
        };

        if query_err == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if query_err != ERROR_SUCCESS {
            return Err(QssError::from_win32("QueryDisplayConfig", query_err.0));
        }

        paths.truncate(num_paths as usize);
        modes.truncate(num_modes as usize);
        return Ok((paths, modes));
    }

    Err(QssError::from_win32(
        "QueryDisplayConfig (retries exhausted)",
        ERROR_INSUFFICIENT_BUFFER.0,
    ))
}

struct TargetEdidInfo {
    friendly_name: String,
    manufacturer_id: u16,
    product_code_id: u16,
    connector_instance: u32,
    device_path: String,
    output_tech: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY,
}

fn get_target_edid_info(adapter_id: LUID, target_id: u32) -> Option<TargetEdidInfo> {
    let mut req = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: adapter_id,
            id: target_id,
        },
        ..Default::default()
    };

    // SAFETY: `req.header` is initialized with exact type and struct byte size.
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut req.header) };
    if status != 0 {
        return None;
    }

    Some(TargetEdidInfo {
        friendly_name: utf16_slice_to_string(&req.monitorFriendlyDeviceName),
        manufacturer_id: req.edidManufactureId,
        product_code_id: req.edidProductCodeId,
        connector_instance: req.connectorInstance,
        device_path: utf16_slice_to_string(&req.monitorDevicePath),
        output_tech: req.outputTechnology,
    })
}

fn get_target_preferred_mode(
    adapter_id: LUID,
    target_id: u32,
) -> Option<(Resolution, Option<u32>)> {
    let mut req = DISPLAYCONFIG_TARGET_PREFERRED_MODE {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE,
            size: size_of::<DISPLAYCONFIG_TARGET_PREFERRED_MODE>() as u32,
            adapterId: adapter_id,
            id: target_id,
        },
        ..Default::default()
    };

    // SAFETY: `req.header` is initialized with exact type and struct byte size.
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut req.header) };
    if status != 0 || req.width == 0 || req.height == 0 {
        return None;
    }

    let hz = rational_to_hz(req.targetMode.targetVideoSignalInfo.vSyncFreq);
    Some((Resolution::new(req.width, req.height), hz))
}

fn get_source_gdi_name(adapter_id: LUID, source_id: u32) -> Option<String> {
    let mut req = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: adapter_id,
            id: source_id,
        },
        ..Default::default()
    };

    // SAFETY: `req.header` is initialized with exact type and struct byte size.
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut req.header) };
    if status != 0 {
        return None;
    }

    let name = utf16_slice_to_string(&req.viewGdiDeviceName);
    if name.is_empty() { None } else { Some(name) }
}

/// Enumerates all physically connected displays (both active and disabled) into a `Topology`.
pub fn query_topology() -> Result<Topology> {
    let (paths, modes) = query_raw_all_paths()?;

    // Group `QDC_ALL_PATHS` cartesian paths by `(adapterId, targetInfo.id)`,
    // keeping the `DISPLAYCONFIG_PATH_ACTIVE` entry when one exists.
    let mut chosen_paths: Vec<DISPLAYCONFIG_PATH_INFO> = Vec::new();
    let mut index_by_key: HashMap<AdapterTargetKey, usize> = HashMap::new();

    for path in paths {
        if !path.targetInfo.targetAvailable.as_bool() {
            continue;
        }

        let key = AdapterTargetKey {
            adapter_low: path.targetInfo.adapterId.LowPart,
            adapter_high: path.targetInfo.adapterId.HighPart,
            target_id: path.targetInfo.id,
        };
        let is_active = (path.flags & PATH_ACTIVE_FLAG) != 0;

        if let Some(&existing_idx) = index_by_key.get(&key) {
            let existing_active = (chosen_paths[existing_idx].flags & PATH_ACTIVE_FLAG) != 0;
            if is_active && !existing_active {
                chosen_paths[existing_idx] = path;
            }
        } else {
            index_by_key.insert(key, chosen_paths.len());
            chosen_paths.push(path);
        }
    }

    let mut monitors = Vec::with_capacity(chosen_paths.len());

    for path in chosen_paths {
        let adapter_id = path.targetInfo.adapterId;
        let target_id = path.targetInfo.id;
        let is_active = (path.flags & PATH_ACTIVE_FLAG) != 0;

        let edid = get_target_edid_info(adapter_id, target_id);
        let preferred = get_target_preferred_mode(adapter_id, target_id);

        let mut position = Position::default();
        let mut current_resolution = None;
        let mut current_refresh_hz = rational_to_hz(path.targetInfo.refreshRate);
        let mut gdi_device_name = None;
        let mut supported_modes = Vec::new();
        let mut ccd_source_id = None;

        if is_active {
            let source_id = path.sourceInfo.id;
            ccd_source_id = Some(source_id);
            gdi_device_name = get_source_gdi_name(adapter_id, source_id);

            // SAFETY: Without QDC_VIRTUAL_MODE_AWARE, `Anonymous.modeInfoIdx` is the active union variant.
            let src_mode_idx = unsafe { path.sourceInfo.Anonymous.modeInfoIdx };
            if src_mode_idx != PATH_MODE_IDX_INVALID
                && let Some(mode_entry) = modes.get(src_mode_idx as usize)
                && mode_entry.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            {
                let src_mode = unsafe { mode_entry.Anonymous.sourceMode };
                position = Position::new(src_mode.position.x, src_mode.position.y);
                if src_mode.width > 0 && src_mode.height > 0 {
                    current_resolution = Some(Resolution::new(src_mode.width, src_mode.height));
                }
            }

            let tgt_mode_idx = unsafe { path.targetInfo.Anonymous.modeInfoIdx };
            if tgt_mode_idx != PATH_MODE_IDX_INVALID
                && let Some(mode_entry) = modes.get(tgt_mode_idx as usize)
                && mode_entry.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
            {
                let tgt_mode = unsafe { mode_entry.Anonymous.targetMode };
                if let Some(hz) = rational_to_hz(tgt_mode.targetVideoSignalInfo.vSyncFreq) {
                    current_refresh_hz = Some(hz);
                }
            }

            if let Some(ref gdi_name) = gdi_device_name {
                supported_modes = gdi::enumerate_supported_modes(gdi_name);
                if let Some((gdi_res, gdi_hz)) = gdi::query_current_mode(gdi_name) {
                    if current_resolution.is_none() {
                        current_resolution = Some(gdi_res);
                    }
                    if gdi_hz > 1 {
                        current_refresh_hz = Some(gdi_hz);
                    }
                }
            }
        }

        let (friendly_name, id, output_technology) = if let Some(info) = edid {
            let name = if info.friendly_name.is_empty() {
                "Generic Display".to_string()
            } else {
                info.friendly_name
            };
            let id = MonitorId {
                manufacturer_id: info.manufacturer_id,
                product_code_id: info.product_code_id,
                connector_instance: info.connector_instance,
                device_path: info.device_path,
            };
            (name, id, format_output_tech(info.output_tech))
        } else {
            (
                "Unknown Display".to_string(),
                MonitorId {
                    manufacturer_id: 0,
                    product_code_id: 0,
                    connector_instance: target_id,
                    device_path: String::new(),
                },
                format_output_tech(path.targetInfo.outputTechnology),
            )
        };

        let is_primary = is_active && position.is_origin();

        monitors.push(MonitorInfo {
            id,
            friendly_name,
            gdi_device_name,
            output_technology,
            is_active,
            is_primary,
            position,
            current_resolution,
            preferred_resolution: preferred.map(|(r, _)| r),
            current_refresh_hz,
            preferred_refresh_hz: preferred.and_then(|(_, hz)| hz),
            supported_modes,
            ccd_key: AdapterTargetKey {
                adapter_low: adapter_id.LowPart,
                adapter_high: adapter_id.HighPart,
                target_id,
            },
            ccd_source_id,
        });
    }

    monitors.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| b.is_active.cmp(&a.is_active))
            .then_with(|| a.position.x.cmp(&b.position.x))
            .then_with(|| a.friendly_name.cmp(&b.friendly_name))
    });

    Ok(Topology { monitors })
}

type RefreshTarget = (AdapterTargetKey, Resolution, Option<u32>);
type BuiltDisplayBuffers = (
    Vec<DISPLAYCONFIG_PATH_INFO>,
    Vec<DISPLAYCONFIG_MODE_INFO>,
    Vec<RefreshTarget>,
);

/// Builds the `(new_paths, new_modes, refresh_targets)` arrays for `SetDisplayConfig`
/// from the desired `Topology` and live `QDC_ALL_PATHS` hardware routing table.
fn build_display_config_buffers(
    desired: &Topology,
    all_paths: &[DISPLAYCONFIG_PATH_INFO],
    all_modes: &[DISPLAYCONFIG_MODE_INFO],
) -> Result<BuiltDisplayBuffers> {
    let mut used_sources: HashSet<(u32, i32, u32)> = HashSet::new();
    let mut refresh_targets: Vec<RefreshTarget> = Vec::new();

    for m in desired.monitors.iter().filter(|m| m.is_active) {
        if let Some(active_path) = all_paths.iter().find(|p| {
            (p.flags & PATH_ACTIVE_FLAG) != 0
                && p.targetInfo.adapterId.LowPart == m.ccd_key.adapter_low
                && p.targetInfo.adapterId.HighPart == m.ccd_key.adapter_high
                && p.targetInfo.id == m.ccd_key.target_id
        }) {
            used_sources.insert((
                m.ccd_key.adapter_low,
                m.ccd_key.adapter_high,
                active_path.sourceInfo.id,
            ));
        }
    }

    let mut new_paths: Vec<DISPLAYCONFIG_PATH_INFO> = Vec::new();
    let mut new_modes: Vec<DISPLAYCONFIG_MODE_INFO> = Vec::new();

    for m in desired.monitors.iter().filter(|m| m.is_active) {
        let desired_res = m
            .current_resolution
            .or(m.preferred_resolution)
            .unwrap_or(Resolution::new(1920, 1080));

        let existing_active = all_paths.iter().find(|p| {
            (p.flags & PATH_ACTIVE_FLAG) != 0
                && p.targetInfo.adapterId.LowPart == m.ccd_key.adapter_low
                && p.targetInfo.adapterId.HighPart == m.ccd_key.adapter_high
                && p.targetInfo.id == m.ccd_key.target_id
        });

        if let Some(raw_path) = existing_active {
            let mut path = *raw_path;
            let adapter_id = path.sourceInfo.adapterId;
            let source_id = path.sourceInfo.id;

            let mut same_res = false;
            let old_src_idx = unsafe { path.sourceInfo.Anonymous.modeInfoIdx };
            if old_src_idx != PATH_MODE_IDX_INVALID
                && let Some(old_src_entry) = all_modes.get(old_src_idx as usize)
                && old_src_entry.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            {
                let old_src = unsafe { old_src_entry.Anonymous.sourceMode };
                if old_src.width == desired_res.width && old_src.height == desired_res.height {
                    same_res = true;
                }
            }

            let mut same_hz = true;
            let old_tgt_idx = unsafe { path.targetInfo.Anonymous.modeInfoIdx };
            if let Some(desired_hz) = m.current_refresh_hz
                && old_tgt_idx != PATH_MODE_IDX_INVALID
                && let Some(old_tgt_entry) = all_modes.get(old_tgt_idx as usize)
                && old_tgt_entry.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
            {
                let tgt_mode = unsafe { old_tgt_entry.Anonymous.targetMode };
                if let Some(old_hz) = rational_to_hz(tgt_mode.targetVideoSignalInfo.vSyncFreq)
                    && old_hz != desired_hz
                {
                    same_hz = false;
                }
            }

            let new_src_idx = new_modes.len() as u32;
            new_modes.push(DISPLAYCONFIG_MODE_INFO {
                infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
                id: source_id,
                adapterId: adapter_id,
                Anonymous: DISPLAYCONFIG_MODE_INFO_0 {
                    sourceMode: DISPLAYCONFIG_SOURCE_MODE {
                        width: desired_res.width,
                        height: desired_res.height,
                        pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
                        position: POINTL {
                            x: m.position.x,
                            y: m.position.y,
                        },
                    },
                },
            });
            path.sourceInfo.Anonymous.modeInfoIdx = new_src_idx;

            if same_res
                && same_hz
                && old_tgt_idx != PATH_MODE_IDX_INVALID
                && let Some(old_tgt_entry) = all_modes.get(old_tgt_idx as usize)
                && old_tgt_entry.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
            {
                let new_tgt_idx = new_modes.len() as u32;
                new_modes.push(*old_tgt_entry);
                path.targetInfo.Anonymous.modeInfoIdx = new_tgt_idx;
            } else {
                path.targetInfo.Anonymous.modeInfoIdx = PATH_MODE_IDX_INVALID;
                refresh_targets.push((m.ccd_key, desired_res, m.current_refresh_hz));
            }

            new_paths.push(path);
        } else {
            let candidate = all_paths
                .iter()
                .find(|p| {
                    p.targetInfo.targetAvailable.as_bool()
                        && p.targetInfo.adapterId.LowPart == m.ccd_key.adapter_low
                        && p.targetInfo.adapterId.HighPart == m.ccd_key.adapter_high
                        && p.targetInfo.id == m.ccd_key.target_id
                        && !used_sources.contains(&(
                            p.sourceInfo.adapterId.LowPart,
                            p.sourceInfo.adapterId.HighPart,
                            p.sourceInfo.id,
                        ))
                })
                .ok_or(QssError::NoFreeSourceId {
                    low: m.ccd_key.adapter_low,
                    high: m.ccd_key.adapter_high,
                })?;

            let mut path = *candidate;
            let adapter_id = path.sourceInfo.adapterId;
            let source_id = path.sourceInfo.id;
            used_sources.insert((adapter_id.LowPart, adapter_id.HighPart, source_id));

            path.flags = PATH_ACTIVE_FLAG;
            path.sourceInfo.statusFlags = 0;
            path.targetInfo.statusFlags = 0;
            if path.targetInfo.rotation.0 == 0 {
                path.targetInfo.rotation = DISPLAYCONFIG_ROTATION_IDENTITY;
            }
            if path.targetInfo.scaling.0 == 0 {
                path.targetInfo.scaling = DISPLAYCONFIG_SCALING_IDENTITY;
            }
            if path.targetInfo.scanLineOrdering.0 < 0 {
                path.targetInfo.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED;
            }

            let new_src_idx = new_modes.len() as u32;
            new_modes.push(DISPLAYCONFIG_MODE_INFO {
                infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
                id: source_id,
                adapterId: adapter_id,
                Anonymous: DISPLAYCONFIG_MODE_INFO_0 {
                    sourceMode: DISPLAYCONFIG_SOURCE_MODE {
                        width: desired_res.width,
                        height: desired_res.height,
                        pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
                        position: POINTL {
                            x: m.position.x,
                            y: m.position.y,
                        },
                    },
                },
            });

            path.sourceInfo.Anonymous.modeInfoIdx = new_src_idx;
            path.targetInfo.Anonymous.modeInfoIdx = PATH_MODE_IDX_INVALID;
            path.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL {
                Numerator: 0,
                Denominator: 0,
            };

            new_paths.push(path);
            refresh_targets.push((m.ccd_key, desired_res, m.current_refresh_hz));
        }
    }

    if new_paths.is_empty() {
        return Err(QssError::NoActiveDisplays);
    }

    Ok((new_paths, new_modes, refresh_targets))
}

/// Validates and (unless `dry_run` is true) atomically applies the desired `Topology`
/// via Windows CCD `SetDisplayConfig`, then applies requested or maximum refresh rates via GDI.
pub fn apply_topology(desired: &Topology, dry_run: bool) -> Result<()> {
    let (all_paths, all_modes) = query_raw_all_paths()?;
    let (new_paths, new_modes, refresh_targets) =
        build_display_config_buffers(desired, &all_paths, &all_modes)?;

    let validate_flags = SDC_VALIDATE | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
    // SAFETY: Slices point to valid `DISPLAYCONFIG_PATH_INFO` and `DISPLAYCONFIG_MODE_INFO` buffers.
    let val_code = unsafe { SetDisplayConfig(Some(&new_paths), Some(&new_modes), validate_flags) };
    if val_code != 0 {
        let code = val_code as u32;
        let err = QssError::from_win32("SetDisplayConfig(SDC_VALIDATE)", code);
        return Err(QssError::ValidationFailed {
            code,
            message: err.to_string(),
        });
    }

    if dry_run {
        return Ok(());
    }

    let apply_flags =
        SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE;
    // SAFETY: Validated above with `SDC_VALIDATE`.
    let apply_code = unsafe { SetDisplayConfig(Some(&new_paths), Some(&new_modes), apply_flags) };
    if apply_code != 0 {
        return Err(QssError::from_win32(
            "SetDisplayConfig(SDC_APPLY)",
            apply_code as u32,
        ));
    }

    if !refresh_targets.is_empty()
        && let Ok(updated_topology) = query_topology()
    {
        for (target_key, target_res, desired_hz) in refresh_targets {
            if let Some(mon) = updated_topology.find_by_key(target_key)
                && let Some(ref gdi_name) = mon.gdi_device_name
            {
                let _ = gdi::ensure_refresh_rate(gdi_name, target_res, desired_hz);
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;
    use crate::model::Placement;

    #[test]
    fn live_query_and_buffer_builder_assigns_distinct_valid_sources_and_origin() {
        let mut topo = query_topology().expect("query_topology should succeed");
        let (all_paths, all_modes) = query_raw_all_paths().expect("raw paths should succeed");

        if let Some(disabled) = topo.monitors.iter().find(|m| !m.is_active).cloned() {
            let res = disabled
                .effective_resolution()
                .unwrap_or(Resolution::new(1920, 1080));
            layout::enable_monitor(
                &mut topo,
                disabled.ccd_key,
                Placement::Right,
                res,
                disabled.preferred_refresh_hz,
                false,
            )
            .unwrap();
            layout::set_primary(&mut topo, disabled.ccd_key).unwrap();

            let (new_paths, new_modes, _) =
                build_display_config_buffers(&topo, &all_paths, &all_modes)
                    .expect("buffer building should find a free hardware source_id");

            let mut sources = HashSet::new();
            let mut origin_count = 0;
            for p in &new_paths {
                assert_ne!(p.flags & PATH_ACTIVE_FLAG, 0);
                assert_ne!(p.targetInfo.rotation.0, 0);
                assert_ne!(p.targetInfo.scaling.0, 0);
                assert!(sources.insert((
                    p.sourceInfo.adapterId.LowPart,
                    p.sourceInfo.adapterId.HighPart,
                    p.sourceInfo.id
                )));

                let src_idx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx };
                let src_mode = unsafe { new_modes[src_idx as usize].Anonymous.sourceMode };
                if src_mode.position.x == 0 && src_mode.position.y == 0 {
                    origin_count += 1;
                }
            }
            assert_eq!(origin_count, 1, "exactly one monitor must be at (0, 0)");
        }
    }
}
