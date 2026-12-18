use crate::cache;
use crate::error::{Result, VireventError};
use crate::model::{
    AdapterTargetKey, DisplayMode, DisplayOrientation, MonitorId, MonitorInfo, Position,
    Resolution, STANDARD_DPI_SCALES, Topology,
};
use crate::win32::gdi;
use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
    DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_MODE_INFO_0, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
    DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_SDI, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_PIXELFORMAT_32BPP,
    DISPLAYCONFIG_RATIONAL, DISPLAYCONFIG_ROTATION, DISPLAYCONFIG_ROTATION_IDENTITY,
    DISPLAYCONFIG_ROTATION_ROTATE90, DISPLAYCONFIG_ROTATION_ROTATE180,
    DISPLAYCONFIG_ROTATION_ROTATE270, DISPLAYCONFIG_SCALING_IDENTITY,
    DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED, DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE,
    DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE_0, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_PREFERRED_MODE, DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY,
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ALL_PATHS, QueryDisplayConfig, SDC_ALLOW_CHANGES, SDC_APPLY, SDC_SAVE_TO_DATABASE,
    SDC_USE_SUPPLIED_DISPLAY_CONFIG, SDC_VALIDATE, SetDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LUID, POINTL};

const PATH_ACTIVE_FLAG: u32 = 0x0000_0001; // DISPLAYCONFIG_PATH_ACTIVE
const PATH_MODE_IDX_INVALID: u32 = 0xFFFF_FFFF; // DISPLAYCONFIG_PATH_MODE_IDX_INVALID

// Windows 11 24H2+ (SDK 26100) HDR device info packet types
const DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
const DEVICE_INFO_SET_HDR_STATE: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(16);

// Windows 10/11 CCD internal per-monitor DPI source packets (-3 get, -4 set)
const DEVICE_INFO_GET_DPI_SCALE: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(-3);
const DEVICE_INFO_SET_DPI_SCALE: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(-4);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DisplayConfigGetAdvancedColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
    active_color_mode: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DisplayConfigSetHdrState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DpiScaleGetPacket {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min_scale_rel: i32,
    cur_scale_rel: i32,
    max_scale_rel: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DpiScaleSetPacket {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    scale_rel: i32,
}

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

fn rotation_to_orientation(rot: DISPLAYCONFIG_ROTATION) -> DisplayOrientation {
    match rot {
        DISPLAYCONFIG_ROTATION_ROTATE90 => DisplayOrientation::Portrait,
        DISPLAYCONFIG_ROTATION_ROTATE180 => DisplayOrientation::LandscapeFlipped,
        DISPLAYCONFIG_ROTATION_ROTATE270 => DisplayOrientation::PortraitFlipped,
        _ => DisplayOrientation::Landscape,
    }
}

fn orientation_to_rotation(o: DisplayOrientation) -> DISPLAYCONFIG_ROTATION {
    match o {
        DisplayOrientation::Landscape => DISPLAYCONFIG_ROTATION_IDENTITY,
        DisplayOrientation::Portrait => DISPLAYCONFIG_ROTATION_ROTATE90,
        DisplayOrientation::LandscapeFlipped => DISPLAYCONFIG_ROTATION_ROTATE180,
        DisplayOrientation::PortraitFlipped => DISPLAYCONFIG_ROTATION_ROTATE270,
    }
}

/// Queries `(hdr_supported, hdr_enabled)` for a CCD target, trying Windows 11 24H2+
/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2` first and falling back to `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO`.
pub fn query_target_hdr_info(adapter_id: LUID, target_id: u32) -> (bool, bool) {
    let mut req2 = DisplayConfigGetAdvancedColorInfo2 {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2,
            size: size_of::<DisplayConfigGetAdvancedColorInfo2>() as u32,
            adapterId: adapter_id,
            id: target_id,
        },
        ..Default::default()
    };

    // SAFETY: `req2` is `#[repr(C)]` starting with `DISPLAYCONFIG_DEVICE_INFO_HEADER` of exact size 36.
    let status2 = unsafe { DisplayConfigGetDeviceInfo(&mut req2.header) };
    if status2 == 0 {
        // Bit 4 (0x10): highDynamicRangeSupported, Bit 5 (0x20): highDynamicRangeUserEnabled, active_color_mode == 2 (HDR)
        let hdr_supported = (req2.value & 0x10) != 0;
        let hdr_enabled =
            hdr_supported && ((req2.value & 0x20) != 0 || req2.active_color_mode == 2);
        return (hdr_supported, hdr_enabled);
    }

    let mut req = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
            adapterId: adapter_id,
            id: target_id,
        },
        ..Default::default()
    };

    // SAFETY: `req` is initialized with exact type and struct byte size.
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut req.header) };
    if status == 0 {
        let bits = unsafe { req.Anonymous.value };
        // Bit 0 (0x1): advancedColorSupported, Bit 1 (0x2): advancedColorEnabled, Bit 3 (0x8): forceDisabled
        let supported = (bits & 0x01) != 0 && (bits & 0x08) == 0;
        let enabled = supported && (bits & 0x02) != 0;
        (supported, enabled)
    } else {
        (false, false)
    }
}

/// Enables or disables HDR on a specific CCD target.
/// Uses Windows 11 24H2+ `DISPLAYCONFIG_SET_HDR_STATE` first, falling back to `DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE`.
pub fn set_target_hdr_state(adapter_id: LUID, target_id: u32, enable: bool) -> Result<()> {
    let hdr_packet = DisplayConfigSetHdrState {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DEVICE_INFO_SET_HDR_STATE,
            size: size_of::<DisplayConfigSetHdrState>() as u32,
            adapterId: adapter_id,
            id: target_id,
        },
        value: u32::from(enable),
    };

    // SAFETY: `hdr_packet` is `#[repr(C)]` starting with valid `DISPLAYCONFIG_DEVICE_INFO_HEADER`.
    let status_24h2 = unsafe { DisplayConfigSetDeviceInfo(&hdr_packet.header) };
    if status_24h2 == 0 {
        return Ok(());
    }

    let legacy_packet = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
            size: size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>() as u32,
            adapterId: adapter_id,
            id: target_id,
        },
        Anonymous: DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE_0 {
            value: u32::from(enable),
        },
    };

    // SAFETY: `legacy_packet` has exact header type and size.
    let status_legacy = unsafe { DisplayConfigSetDeviceInfo(&legacy_packet.header) };
    if status_legacy == 0 {
        Ok(())
    } else {
        Err(VireventError::from_win32(
            "DisplayConfigSetDeviceInfo(SET_HDR_STATE)",
            status_legacy as u32,
        ))
    }
}

/// Queries `(current_scale_percent, recommended_scale_percent, supported_scales)` for an active CCD source.
pub fn query_source_dpi_scale(adapter_id: LUID, source_id: u32) -> Option<(u32, u32, Vec<u32>)> {
    let mut pkt = DpiScaleGetPacket {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DEVICE_INFO_GET_DPI_SCALE,
            size: size_of::<DpiScaleGetPacket>() as u32,
            adapterId: adapter_id,
            id: source_id,
        },
        ..Default::default()
    };

    // SAFETY: `pkt` is `#[repr(C)]` of exact size 32 bytes for packet type -3.
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut pkt.header) };
    if status != 0 {
        return None;
    }

    let rec_idx_i32 = -pkt.min_scale_rel;
    if rec_idx_i32 < 0 || (rec_idx_i32 as usize) >= STANDARD_DPI_SCALES.len() {
        return None;
    }

    let cur_idx_i32 =
        (rec_idx_i32 + pkt.cur_scale_rel).clamp(0, (STANDARD_DPI_SCALES.len() - 1) as i32);
    let max_idx_i32 =
        (rec_idx_i32 + pkt.max_scale_rel).clamp(0, (STANDARD_DPI_SCALES.len() - 1) as i32);

    let recommended = STANDARD_DPI_SCALES[rec_idx_i32 as usize];
    let current = STANDARD_DPI_SCALES[cur_idx_i32 as usize];
    let supported = STANDARD_DPI_SCALES[..=(max_idx_i32 as usize)].to_vec();

    Some((current, recommended, supported))
}

/// Sets the per-monitor DPI scaling percentage (e.g. `100`, `125`, `150`, `200`) on an active CCD source
/// immediately without requiring a Windows sign-out.
pub fn set_source_dpi_scale(adapter_id: LUID, source_id: u32, desired_percent: u32) -> Result<()> {
    let mut get_pkt = DpiScaleGetPacket {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DEVICE_INFO_GET_DPI_SCALE,
            size: size_of::<DpiScaleGetPacket>() as u32,
            adapterId: adapter_id,
            id: source_id,
        },
        ..Default::default()
    };

    // SAFETY: Valid 32-byte `DpiScaleGetPacket`.
    let get_status = unsafe { DisplayConfigGetDeviceInfo(&mut get_pkt.header) };
    if get_status != 0 {
        return Err(VireventError::from_win32(
            "DisplayConfigGetDeviceInfo(GET_DPI_SCALE)",
            get_status as u32,
        ));
    }

    let rec_idx = -get_pkt.min_scale_rel;
    let max_idx =
        (rec_idx + get_pkt.max_scale_rel).clamp(0, (STANDARD_DPI_SCALES.len() - 1) as i32);

    // Find closest supported index in STANDARD_DPI_SCALES[0..=max_idx]
    let desired_idx = STANDARD_DPI_SCALES[..=(max_idx as usize)]
        .iter()
        .enumerate()
        .min_by_key(|(_, val)| val.abs_diff(desired_percent))
        .map(|(idx, _)| idx as i32)
        .unwrap_or(rec_idx);

    let rel = desired_idx - rec_idx;
    if rel == get_pkt.cur_scale_rel {
        return Ok(());
    }

    let set_pkt = DpiScaleSetPacket {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DEVICE_INFO_SET_DPI_SCALE,
            size: size_of::<DpiScaleSetPacket>() as u32,
            adapterId: adapter_id,
            id: source_id,
        },
        scale_rel: rel,
    };

    // SAFETY: Valid 24-byte `DpiScaleSetPacket` for packet type -4.
    let set_status = unsafe { DisplayConfigSetDeviceInfo(&set_pkt.header) };
    if set_status == 0 {
        Ok(())
    } else {
        Err(VireventError::from_win32(
            "DisplayConfigSetDeviceInfo(SET_DPI_SCALE)",
            set_status as u32,
        ))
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
            return Err(VireventError::from_win32(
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
            return Err(VireventError::from_win32("QueryDisplayConfig", query_err.0));
        }

        paths.truncate(num_paths as usize);
        modes.truncate(num_modes as usize);
        return Ok((paths, modes));
    }

    Err(VireventError::from_win32(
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

/// Enumerates all physically connected displays (both active and disabled) into a `Topology`,
/// including EDID, HDR state, per-monitor DPI scale, rotation, clone groups, and cached capabilities.
pub fn query_topology() -> Result<Topology> {
    let (paths, modes) = query_raw_all_paths()?;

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
        let (hdr_supported, hdr_enabled) = query_target_hdr_info(adapter_id, target_id);

        let mut position = Position::default();
        let mut current_resolution = None;
        let mut current_refresh_hz = rational_to_hz(path.targetInfo.refreshRate);
        let mut gdi_device_name = None;
        let mut supported_modes = Vec::new();
        let mut ccd_source_id = None;
        let mut orientation = DisplayOrientation::Landscape;
        let mut scale_percent = 100;
        let mut recommended_scale_percent = 100;
        let mut supported_scales = Vec::new();

        if is_active {
            let source_id = path.sourceInfo.id;
            ccd_source_id = Some(source_id);
            orientation = rotation_to_orientation(path.targetInfo.rotation);
            gdi_device_name = get_source_gdi_name(adapter_id, source_id);

            if let Some((cur_s, rec_s, avail_s)) = query_source_dpi_scale(adapter_id, source_id) {
                scale_percent = cur_s;
                recommended_scale_percent = rec_s;
                supported_scales = avail_s;
            }

            // SAFETY: Without QDC_VIRTUAL_MODE_AWARE, `Anonymous.modeInfoIdx` is the active union variant.
            let src_mode_idx = unsafe { path.sourceInfo.Anonymous.modeInfoIdx };
            if src_mode_idx != PATH_MODE_IDX_INVALID
                && let Some(mode_entry) = modes.get(src_mode_idx as usize)
                && mode_entry.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            {
                let src_mode = unsafe { mode_entry.Anonymous.sourceMode };
                position = Position::new(src_mode.position.x, src_mode.position.y);
                if src_mode.width > 0 && src_mode.height > 0 {
                    let raw_res = Resolution::new(src_mode.width, src_mode.height);
                    current_resolution = Some(if orientation.is_portrait() {
                        raw_res.swapped()
                    } else {
                        raw_res
                    });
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
                let raw_modes = gdi::enumerate_supported_modes(gdi_name);
                supported_modes = if orientation.is_portrait() {
                    raw_modes
                        .into_iter()
                        .map(|m| DisplayMode {
                            width: m.height,
                            height: m.width,
                            ..m
                        })
                        .collect()
                } else {
                    raw_modes
                };

                if let Some((gdi_res, gdi_hz)) = gdi::query_current_mode(gdi_name) {
                    if current_resolution.is_none() {
                        current_resolution = Some(if orientation.is_portrait() {
                            gdi_res.swapped()
                        } else {
                            gdi_res
                        });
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
            is_connected: true,
            position,
            current_resolution,
            preferred_resolution: preferred.map(|(r, _)| r),
            current_refresh_hz,
            preferred_refresh_hz: preferred.and_then(|(_, hz)| hz),
            supported_modes,
            orientation,
            hdr_supported,
            hdr_enabled,
            scale_percent,
            recommended_scale_percent,
            supported_scales,
            clone_of: None,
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

    // Detect duplicate/clone source groups: only the first monitor in a shared `(adapter, source_id)`
    // keeps `is_primary` (if at origin) and `clone_of = None`; secondary targets get `clone_of = Some(master_id)`.
    let mut source_owners: HashMap<(u32, i32, u32), String> = HashMap::new();
    for mon in &mut monitors {
        if mon.is_active
            && let Some(src_id) = mon.ccd_source_id
        {
            let key = (mon.ccd_key.adapter_low, mon.ccd_key.adapter_high, src_id);
            if let Some(master_id) = source_owners.get(&key) {
                mon.clone_of = Some(master_id.clone());
                mon.is_primary = false;
            } else {
                source_owners.insert(key, mon.id.short_id());
            }
        }
    }

    let mut topology = Topology { monitors };
    cache::sync_topology_with_cache(&mut topology);
    Ok(topology)
}

type RefreshTarget = (AdapterTargetKey, Resolution, Option<u32>);
type BuiltDisplayBuffers = (
    Vec<DISPLAYCONFIG_PATH_INFO>,
    Vec<DISPLAYCONFIG_MODE_INFO>,
    Vec<RefreshTarget>,
);

/// Builds the `(new_paths, new_modes, refresh_targets)` arrays for `SetDisplayConfig`
/// from the desired `Topology` and live `QDC_ALL_PATHS` hardware routing table,
/// supporting rotation and hardware clone/duplicate groups.
fn build_display_config_buffers(
    desired: &Topology,
    all_paths: &[DISPLAYCONFIG_PATH_INFO],
    all_modes: &[DISPLAYCONFIG_MODE_INFO],
) -> Result<BuiltDisplayBuffers> {
    let mut used_sources: HashSet<(u32, i32, u32)> = HashSet::new();
    let mut refresh_targets: Vec<RefreshTarget> = Vec::new();

    for m in desired
        .monitors
        .iter()
        .filter(|m| m.is_active && m.clone_of.is_none())
    {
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
    // Maps `master_short_id_uppercase -> (adapter_low, adapter_high, source_id, src_mode_idx, desktop_res)`
    let mut master_sources: HashMap<String, (u32, i32, u32, u32, Resolution)> = HashMap::new();

    // Process master (non-cloned) active monitors first, then cloned monitors
    let mut ordered_active: Vec<&MonitorInfo> =
        desired.monitors.iter().filter(|m| m.is_active).collect();
    ordered_active.sort_by_key(|m| m.clone_of.is_some());

    for m in ordered_active {
        let canonical_res = m
            .current_resolution
            .or(m.preferred_resolution)
            .unwrap_or(Resolution::new(1920, 1080));
        let desired_desktop_res = m.orientation.apply_to_resolution(canonical_res);
        let desired_rot = orientation_to_rotation(m.orientation);

        // Check if this monitor is configured as a duplicate/clone of an active master on the same GPU adapter
        if let Some(ref master_id) = m.clone_of
            && let Some(&(m_low, m_high, shared_src_id, shared_src_mode_idx, master_desktop_res)) =
                master_sources.get(&master_id.to_ascii_uppercase())
            && m_low == m.ccd_key.adapter_low
            && m_high == m.ccd_key.adapter_high
            && let Some(candidate) = all_paths.iter().find(|p| {
                p.targetInfo.targetAvailable.as_bool()
                    && p.targetInfo.adapterId.LowPart == m.ccd_key.adapter_low
                    && p.targetInfo.adapterId.HighPart == m.ccd_key.adapter_high
                    && p.targetInfo.id == m.ccd_key.target_id
                    && p.sourceInfo.id == shared_src_id
            })
        {
            let mut path = *candidate;
            path.flags = PATH_ACTIVE_FLAG;
            path.sourceInfo.statusFlags = 0;
            path.targetInfo.statusFlags = 0;
            path.targetInfo.rotation = desired_rot;
            if path.targetInfo.scaling.0 == 0 {
                path.targetInfo.scaling = DISPLAYCONFIG_SCALING_IDENTITY;
            }
            if path.targetInfo.scanLineOrdering.0 < 0 {
                path.targetInfo.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED;
            }
            path.sourceInfo.Anonymous.modeInfoIdx = shared_src_mode_idx;
            path.targetInfo.Anonymous.modeInfoIdx = PATH_MODE_IDX_INVALID;
            path.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL {
                Numerator: 0,
                Denominator: 0,
            };
            new_paths.push(path);
            refresh_targets.push((m.ccd_key, master_desktop_res, m.current_refresh_hz));
            continue;
        }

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
            let same_rot = path.targetInfo.rotation == desired_rot;
            path.targetInfo.rotation = desired_rot;

            let mut same_res = false;
            let old_src_idx = unsafe { path.sourceInfo.Anonymous.modeInfoIdx };
            if old_src_idx != PATH_MODE_IDX_INVALID
                && let Some(old_src_entry) = all_modes.get(old_src_idx as usize)
                && old_src_entry.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            {
                let old_src = unsafe { old_src_entry.Anonymous.sourceMode };
                if old_src.width == desired_desktop_res.width
                    && old_src.height == desired_desktop_res.height
                {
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
                        width: desired_desktop_res.width,
                        height: desired_desktop_res.height,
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
                && same_rot
                && old_tgt_idx != PATH_MODE_IDX_INVALID
                && let Some(old_tgt_entry) = all_modes.get(old_tgt_idx as usize)
                && old_tgt_entry.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
            {
                let new_tgt_idx = new_modes.len() as u32;
                new_modes.push(*old_tgt_entry);
                path.targetInfo.Anonymous.modeInfoIdx = new_tgt_idx;
            } else {
                path.targetInfo.Anonymous.modeInfoIdx = PATH_MODE_IDX_INVALID;
                refresh_targets.push((m.ccd_key, desired_desktop_res, m.current_refresh_hz));
            }

            master_sources.insert(
                m.id.short_id().to_ascii_uppercase(),
                (
                    adapter_id.LowPart,
                    adapter_id.HighPart,
                    source_id,
                    new_src_idx,
                    desired_desktop_res,
                ),
            );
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
                .ok_or(VireventError::NoFreeSourceId {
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
            path.targetInfo.rotation = desired_rot;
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
                        width: desired_desktop_res.width,
                        height: desired_desktop_res.height,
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

            master_sources.insert(
                m.id.short_id().to_ascii_uppercase(),
                (
                    adapter_id.LowPart,
                    adapter_id.HighPart,
                    source_id,
                    new_src_idx,
                    desired_desktop_res,
                ),
            );
            new_paths.push(path);
            refresh_targets.push((m.ccd_key, desired_desktop_res, m.current_refresh_hz));
        }
    }

    if new_paths.is_empty() {
        return Err(VireventError::NoActiveDisplays);
    }

    Ok((new_paths, new_modes, refresh_targets))
}

/// Summary of post-topology display operations (GDI refresh rate, HDR state, per-monitor DPI scale).
/// When `warnings` is non-empty, `SetDisplayConfig` succeeded for the core topology, but one or more
/// secondary hardware settings were rejected by the display driver.
#[derive(Debug, Clone, Default)]
pub struct ApplyReport {
    pub warnings: Vec<String>,
}

impl ApplyReport {
    pub fn is_clean(&self) -> bool {
        self.warnings.is_empty()
    }
}

/// Validates and (unless `dry_run` is true) atomically applies the desired `Topology`
/// via Windows CCD `SetDisplayConfig`, then applies requested refresh rates (GDI),
/// per-monitor HDR state, and per-monitor DPI scaling, returning any non-fatal secondary warnings.
pub fn apply_topology(desired: &Topology, dry_run: bool) -> Result<ApplyReport> {
    let (all_paths, all_modes) = query_raw_all_paths()?;
    let (new_paths, new_modes, refresh_targets) =
        build_display_config_buffers(desired, &all_paths, &all_modes)?;

    let validate_flags = SDC_VALIDATE | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
    // SAFETY: Slices point to valid `DISPLAYCONFIG_PATH_INFO` and `DISPLAYCONFIG_MODE_INFO` buffers.
    let val_code = unsafe { SetDisplayConfig(Some(&new_paths), Some(&new_modes), validate_flags) };
    if val_code != 0 {
        let code = val_code as u32;
        let err = VireventError::from_win32("SetDisplayConfig(SDC_VALIDATE)", code);
        return Err(VireventError::ValidationFailed {
            code,
            message: err.to_string(),
        });
    }

    if dry_run {
        return Ok(ApplyReport::default());
    }

    let apply_flags =
        SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE;
    // SAFETY: Validated above with `SDC_VALIDATE`.
    let apply_code = unsafe { SetDisplayConfig(Some(&new_paths), Some(&new_modes), apply_flags) };
    if apply_code != 0 {
        return Err(VireventError::from_win32(
            "SetDisplayConfig(SDC_APPLY)",
            apply_code as u32,
        ));
    }

    let mut report = ApplyReport::default();

    match query_topology() {
        Ok(updated_topology) => {
            // 1. Ensure exact GDI refresh rates on newly activated / mode-changed monitors
            for (target_key, target_desktop_res, desired_hz) in refresh_targets {
                if let Some(mon) = updated_topology.find_by_key(target_key)
                    && let Some(ref gdi_name) = mon.gdi_device_name
                    && let Err(err) =
                        gdi::ensure_refresh_rate(gdi_name, target_desktop_res, desired_hz)
                {
                    report.warnings.push(format!(
                        "{}: failed to apply refresh rate ({err})",
                        mon.display_label()
                    ));
                }
            }

            // 2. Apply per-monitor HDR and DPI scaling on active displays
            for desired_mon in desired.monitors.iter().filter(|m| m.is_active) {
                if let Some(live_mon) = updated_topology.find_by_key(desired_mon.ccd_key) {
                    let adapter_id = LUID {
                        LowPart: live_mon.ccd_key.adapter_low,
                        HighPart: live_mon.ccd_key.adapter_high,
                    };

                    if live_mon.hdr_supported
                        && live_mon.hdr_enabled != desired_mon.hdr_enabled
                        && let Err(err) = set_target_hdr_state(
                            adapter_id,
                            live_mon.ccd_key.target_id,
                            desired_mon.hdr_enabled,
                        )
                    {
                        let state_str = if desired_mon.hdr_enabled { "ON" } else { "OFF" };
                        report.warnings.push(format!(
                            "{}: failed to set HDR {state_str} ({err})",
                            live_mon.display_label()
                        ));
                    }

                    if desired_mon.clone_of.is_none()
                        && desired_mon.scale_percent >= 100
                        && live_mon.scale_percent != desired_mon.scale_percent
                        && let Some(source_id) = live_mon.ccd_source_id
                        && let Err(err) =
                            set_source_dpi_scale(adapter_id, source_id, desired_mon.scale_percent)
                    {
                        report.warnings.push(format!(
                            "{}: failed to set DPI scale to {}% ({err})",
                            live_mon.display_label(),
                            desired_mon.scale_percent
                        ));
                    }
                }
            }
        }
        Err(err) => {
            report.warnings.push(format!(
                "Failed to re-query display topology for HDR/DPI/Hz post-apply pass ({err})"
            ));
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;
    use crate::model::Placement;

    #[test]
    fn live_query_and_buffer_builder_assigns_distinct_valid_sources_and_origin() {
        let Ok(mut topo) = query_topology() else {
            // Headless CI VMs (e.g. GitHub Actions `windows-latest` running under Session 0 / BasicDisplay)
            // may return `ERROR_NOT_SUPPORTED` (50) or `ERROR_ACCESS_DENIED` (5) from `QueryDisplayConfig`.
            return;
        };
        let Ok((all_paths, all_modes)) = query_raw_all_paths() else {
            return;
        };

        for m in &topo.monitors {
            if m.is_active {
                assert!(m.scale_percent >= 100 && m.scale_percent <= 500);
                assert!(!m.supported_scales.is_empty());
            }
        }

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
