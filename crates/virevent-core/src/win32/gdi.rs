use crate::error::{Result, VireventError};
use crate::model::{DisplayMode, Resolution};
use std::cmp::Reverse;
use std::mem::size_of;
use windows::Win32::Graphics::Gdi::{
    CDS_TYPE, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_BADFLAGS,
    DISP_CHANGE_BADMODE, DISP_CHANGE_BADPARAM, DISP_CHANGE_FAILED, DISP_CHANGE_NOTUPDATED,
    DISP_CHANGE_RESTART, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH,
    ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_FLAGS, ENUM_DISPLAY_SETTINGS_MODE,
    EnumDisplaySettingsExW,
};
use windows::core::PCWSTR;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Enumerates all supported `(width, height, refresh_hz, bpp)` GDI modes for an active `\\.\DISPLAYx`.
pub fn enumerate_supported_modes(gdi_device_name: &str) -> Vec<DisplayMode> {
    let wide = to_wide_null(gdi_device_name);
    let mut modes: Vec<DisplayMode> = Vec::new();
    let mut mode_idx: u32 = 0;

    loop {
        let mut dev_mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };

        // SAFETY: `wide` is null-terminated UTF-16 and `dev_mode` has `dmSize` initialized.
        let ok = unsafe {
            EnumDisplaySettingsExW(
                PCWSTR(wide.as_ptr()),
                ENUM_DISPLAY_SETTINGS_MODE(mode_idx),
                &mut dev_mode,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
        };

        if !ok.as_bool() {
            break;
        }

        if dev_mode.dmPelsWidth > 0 && dev_mode.dmPelsHeight > 0 && dev_mode.dmDisplayFrequency > 1
        {
            let candidate = DisplayMode {
                width: dev_mode.dmPelsWidth,
                height: dev_mode.dmPelsHeight,
                refresh_hz: dev_mode.dmDisplayFrequency,
                bits_per_pixel: dev_mode.dmBitsPerPel,
            };

            if let Some(existing) = modes.iter_mut().find(|m| {
                m.width == candidate.width
                    && m.height == candidate.height
                    && m.refresh_hz == candidate.refresh_hz
            }) {
                if candidate.bits_per_pixel > existing.bits_per_pixel {
                    *existing = candidate;
                }
            } else {
                modes.push(candidate);
            }
        }

        mode_idx += 1;
    }

    modes.sort_by_key(|a| Reverse((a.width, a.height, a.refresh_hz)));
    modes
}

/// Queries the currently active GDI `(Resolution, refresh_hz)` for `\\.\DISPLAYx`.
pub fn query_current_mode(gdi_device_name: &str) -> Option<(Resolution, u32)> {
    let wide = to_wide_null(gdi_device_name);
    let mut dev_mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };

    // SAFETY: `wide` is null-terminated UTF-16 and `dev_mode` has `dmSize` initialized.
    let ok = unsafe {
        EnumDisplaySettingsExW(
            PCWSTR(wide.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut dev_mode,
            ENUM_DISPLAY_SETTINGS_FLAGS(0),
        )
    };

    if ok.as_bool() && dev_mode.dmPelsWidth > 0 && dev_mode.dmPelsHeight > 0 {
        Some((
            Resolution::new(dev_mode.dmPelsWidth, dev_mode.dmPelsHeight),
            dev_mode.dmDisplayFrequency,
        ))
    } else {
        None
    }
}

/// Ensures the given active `\\.\DISPLAYx` runs at `desired_hz` (if `Some`, picking the closest
/// advertised Hz) or at the maximum supported refresh rate for `target_res` (if `None`).
pub fn ensure_refresh_rate(
    gdi_device_name: &str,
    target_res: Resolution,
    desired_hz: Option<u32>,
) -> Result<Option<u32>> {
    let wide = to_wide_null(gdi_device_name);

    let current_hz = query_current_mode(gdi_device_name)
        .filter(|(res, _)| *res == target_res)
        .map(|(_, hz)| hz)
        .unwrap_or(0);

    let mut chosen_dev_mode: Option<DEVMODEW> = None;
    let mut chosen_hz: u32 = 0;
    let mut mode_idx: u32 = 0;

    loop {
        let mut dev_mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };

        // SAFETY: `wide` is null-terminated UTF-16 and `dev_mode` has `dmSize` initialized.
        let ok = unsafe {
            EnumDisplaySettingsExW(
                PCWSTR(wide.as_ptr()),
                ENUM_DISPLAY_SETTINGS_MODE(mode_idx),
                &mut dev_mode,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
        };

        if !ok.as_bool() {
            break;
        }

        if dev_mode.dmPelsWidth == target_res.width
            && dev_mode.dmPelsHeight == target_res.height
            && dev_mode.dmBitsPerPel >= 32
            && dev_mode.dmDisplayFrequency > 1
        {
            let freq = dev_mode.dmDisplayFrequency;
            let better = match desired_hz {
                None => freq > chosen_hz,
                Some(target_hz) => {
                    if chosen_dev_mode.is_none() {
                        true
                    } else {
                        let new_diff = freq.abs_diff(target_hz);
                        let old_diff = chosen_hz.abs_diff(target_hz);
                        new_diff < old_diff || (new_diff == old_diff && freq > chosen_hz)
                    }
                }
            };

            if better {
                chosen_hz = freq;
                chosen_dev_mode = Some(dev_mode);
            }
        }

        mode_idx += 1;
    }

    let Some(mut target_mode) = chosen_dev_mode else {
        return Ok(None);
    };

    if chosen_hz == current_hz {
        return Ok(None);
    }

    // If no explicit Hz was requested and current Hz is already >= chosen_hz, nothing to upgrade
    if desired_hz.is_none() && current_hz >= chosen_hz {
        return Ok(None);
    }

    target_mode.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;

    // SAFETY: Valid `DEVMODEW` pointer for `ChangeDisplaySettingsExW`.
    let status = unsafe {
        ChangeDisplaySettingsExW(
            PCWSTR(wide.as_ptr()),
            Some(&target_mode),
            None,
            CDS_UPDATEREGISTRY,
            None,
        )
    };

    if status != DISP_CHANGE_SUCCESSFUL {
        return Err(VireventError::GdiChangeFailed {
            device: gdi_device_name.to_string(),
            code: status.0,
            reason: explain_disp_change(status),
        });
    }

    let _ = CDS_TYPE(0);
    Ok(Some(chosen_hz))
}

fn explain_disp_change(code: windows::Win32::Graphics::Gdi::DISP_CHANGE) -> &'static str {
    match code {
        DISP_CHANGE_SUCCESSFUL => "Success",
        DISP_CHANGE_RESTART => "System restart required",
        DISP_CHANGE_FAILED => "Display driver failed the specified mode",
        DISP_CHANGE_BADMODE => "Graphics mode is not supported",
        DISP_CHANGE_NOTUPDATED => "Unable to write settings to registry",
        DISP_CHANGE_BADFLAGS => "Invalid flags passed",
        DISP_CHANGE_BADPARAM => "Invalid parameter passed",
        _ => "Unknown GDI display change error",
    }
}
