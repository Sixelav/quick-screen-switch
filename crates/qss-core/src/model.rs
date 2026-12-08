use crate::error::{QssError, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Stable hardware identifier extracted from EDID and Windows CCD target info.
/// Persists reliably across reboots and `\\.\DISPLAYx` renumbering.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MonitorId {
    pub manufacturer_id: u16,
    pub product_code_id: u16,
    pub connector_instance: u32,
    pub device_path: String,
}

impl MonitorId {
    /// Decodes the 16-bit big-endian compressed ASCII EDID PnP manufacturer ID (e.g. "GSM" for LG, "SAM" for Samsung).
    pub fn manufacturer_code(&self) -> String {
        if self.manufacturer_id == 0 {
            return "UNK".to_string();
        }
        let raw = u16::from_be(self.manufacturer_id);
        let c1 = ((raw >> 10) & 0x1F) as u8;
        let c2 = ((raw >> 5) & 0x1F) as u8;
        let c3 = (raw & 0x1F) as u8;
        if (1..=26).contains(&c1) && (1..=26).contains(&c2) && (1..=26).contains(&c3) {
            format!(
                "{}{}{}",
                (b'A' + c1 - 1) as char,
                (b'A' + c2 - 1) as char,
                (b'A' + c3 - 1) as char
            )
        } else {
            format!("{:04X}", self.manufacturer_id)
        }
    }

    /// Compact human-readable hardware ID (e.g. `SAM-75CB#0`).
    pub fn short_id(&self) -> String {
        format!(
            "{}-{:04X}#{}",
            self.manufacturer_code(),
            self.product_code_id,
            self.connector_instance
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

impl Resolution {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Optional display mode override parsed from `"WIDTHxHEIGHT"` or `"WIDTHxHEIGHT@HZ"` (e.g. `3840x2160` or `3840x2160@144`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeSpec {
    pub resolution: Resolution,
    pub refresh_hz: Option<u32>,
}

impl FromStr for ModeSpec {
    type Err = QssError;

    fn from_str(s: &str) -> Result<Self> {
        let (res_part, hz_part) = match s.split_once('@') {
            Some((r, h)) => (r, Some(h.trim_end_matches("Hz").trim_end_matches("hz"))),
            None => (s, None),
        };

        let (w_str, h_str) = res_part
            .split_once('x')
            .or_else(|| res_part.split_once('X'))
            .ok_or_else(|| QssError::InvalidFormat {
                field: "mode",
                value: s.to_string(),
                expected: "WIDTHxHEIGHT or WIDTHxHEIGHT@HZ (e.g. 3840x2160@144)",
            })?;

        let width: u32 = w_str.parse().map_err(|_| QssError::InvalidFormat {
            field: "mode width",
            value: s.to_string(),
            expected: "positive integer width (e.g. 3840x2160)",
        })?;
        let height: u32 = h_str.parse().map_err(|_| QssError::InvalidFormat {
            field: "mode height",
            value: s.to_string(),
            expected: "positive integer height (e.g. 3840x2160)",
        })?;

        if width == 0 || height == 0 {
            return Err(QssError::InvalidFormat {
                field: "mode",
                value: s.to_string(),
                expected: "non-zero WIDTHxHEIGHT",
            });
        }

        let refresh_hz = match hz_part {
            Some(hz_s) => {
                let hz: u32 = hz_s.parse().map_err(|_| QssError::InvalidFormat {
                    field: "refresh rate",
                    value: s.to_string(),
                    expected: "WIDTHxHEIGHT@HZ (e.g. 3840x2160@120)",
                })?;
                if hz == 0 {
                    return Err(QssError::InvalidFormat {
                        field: "refresh rate",
                        value: s.to_string(),
                        expected: "positive integer Hz",
                    });
                }
                Some(hz)
            }
            None => None,
        };

        Ok(Self {
            resolution: Resolution::new(width, height),
            refresh_hz,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

impl Position {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub const fn is_origin(&self) -> bool {
        self.x == 0 && self.y == 0
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

/// Relative or exact placement strategy when enabling a monitor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Placement {
    #[default]
    Right,
    Left,
    Above,
    Below,
    Exact(Position),
}

impl FromStr for Placement {
    type Err = QssError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "right" => Ok(Self::Right),
            "left" => Ok(Self::Left),
            "above" | "top" => Ok(Self::Above),
            "below" | "bottom" => Ok(Self::Below),
            other => {
                let (xs, ys) = other
                    .split_once(',')
                    .ok_or_else(|| QssError::InvalidFormat {
                        field: "position",
                        value: s.to_string(),
                        expected: "'right', 'left', 'above', 'below', or 'X,Y' (e.g. 2560,0)",
                    })?;
                let x: i32 = xs.trim().parse().map_err(|_| QssError::InvalidFormat {
                    field: "position X",
                    value: s.to_string(),
                    expected: "integer X,Y coordinates (e.g. 2560,0)",
                })?;
                let y: i32 = ys.trim().parse().map_err(|_| QssError::InvalidFormat {
                    field: "position Y",
                    value: s.to_string(),
                    expected: "integer X,Y coordinates (e.g. 2560,0)",
                })?;
                Ok(Self::Exact(Position::new(x, y)))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub bits_per_pixel: u32,
}

/// Runtime CCD adapter + target identifier used to match a monitor back to Windows CCD paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AdapterTargetKey {
    pub adapter_low: u32,
    pub adapter_high: i32,
    pub target_id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub friendly_name: String,
    pub gdi_device_name: Option<String>,
    pub output_technology: String,
    pub is_active: bool,
    pub is_primary: bool,
    pub position: Position,
    pub current_resolution: Option<Resolution>,
    pub preferred_resolution: Option<Resolution>,
    /// Desired or currently active vertical refresh rate in Hz.
    pub current_refresh_hz: Option<u32>,
    pub preferred_refresh_hz: Option<u32>,
    pub supported_modes: Vec<DisplayMode>,
    pub ccd_key: AdapterTargetKey,
    pub ccd_source_id: Option<u32>,
}

impl MonitorInfo {
    pub fn display_label(&self) -> String {
        if self.friendly_name.is_empty() {
            self.id.short_id()
        } else {
            format!("{} ({})", self.friendly_name, self.id.short_id())
        }
    }

    pub fn effective_resolution(&self) -> Option<Resolution> {
        self.current_resolution.or(self.preferred_resolution)
    }

    pub fn effective_refresh_hz(&self) -> Option<u32> {
        self.current_refresh_hz.or(self.preferred_refresh_hz)
    }

    pub fn best_refresh_for(&self, res: Resolution) -> Option<u32> {
        self.supported_modes
            .iter()
            .filter(|m| m.width == res.width && m.height == res.height)
            .map(|m| m.refresh_hz)
            .max()
            .or_else(|| {
                if self.preferred_resolution == Some(res) {
                    self.preferred_refresh_hz
                } else {
                    None
                }
            })
    }
}

impl fmt::Display for MonitorInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let gdi = self.gdi_device_name.as_deref().unwrap_or("detached");
        let status = if self.is_active { "Active" } else { "Disabled" };
        let primary = if self.is_primary { " [PRIMARY]" } else { "" };
        let res = self
            .effective_resolution()
            .map(|r| r.to_string())
            .unwrap_or_else(|| "?x?".to_string());
        let hz = self
            .effective_refresh_hz()
            .map(|h| format!(" @ {h}Hz"))
            .unwrap_or_default();
        let pos = if self.is_active {
            format!(" pos {}", self.position)
        } else {
            String::new()
        };

        write!(
            f,
            "[{status}]{primary} {} ({}, {gdi}) — {res}{hz}{pos}",
            self.display_label(),
            self.output_technology,
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Topology {
    pub monitors: Vec<MonitorInfo>,
}

impl Topology {
    pub fn find_by_key(&self, key: AdapterTargetKey) -> Option<&MonitorInfo> {
        self.monitors.iter().find(|m| m.ccd_key == key)
    }

    pub fn find_by_key_mut(&mut self, key: AdapterTargetKey) -> Option<&mut MonitorInfo> {
        self.monitors.iter_mut().find(|m| m.ccd_key == key)
    }

    /// Resolves a user-supplied monitor selector against connected displays:
    /// 1. Exact EDID short ID (`SAM-75CB#0`, case-insensitive) or exact `device_path`
    /// 2. Exact GDI name (`\\.\DISPLAY1` or `DISPLAY1`, case-insensitive)
    /// 3. Exact friendly EDID name (`Philips UHDTV`, case-insensitive)
    /// 4. Unique case-insensitive substring match on friendly name or EDID short ID (`Philips`, `Odyssey`)
    pub fn resolve_monitor(&self, selector: &str) -> Result<&MonitorInfo> {
        let q = selector.trim();
        if q.is_empty() {
            return Err(QssError::MonitorNotFound(selector.to_string()));
        }
        let q_upper = q.to_ascii_uppercase();

        // 1. Exact short_id or device_path
        if let Some(m) = self.monitors.iter().find(|m| {
            m.id.short_id().eq_ignore_ascii_case(q)
                || (!m.id.device_path.is_empty() && m.id.device_path.eq_ignore_ascii_case(q))
        }) {
            return Ok(m);
        }

        // 2. Exact GDI device name (`\\.\DISPLAY1` or `DISPLAY1`)
        let normalized_gdi = if q_upper.starts_with("DISPLAY") {
            format!("\\\\.\\{q_upper}")
        } else {
            q_upper.clone()
        };
        if let Some(m) = self.monitors.iter().find(|m| {
            m.gdi_device_name
                .as_deref()
                .is_some_and(|g| g.eq_ignore_ascii_case(&normalized_gdi))
        }) {
            return Ok(m);
        }

        // 3. Exact friendly name
        let exact_name_matches: Vec<&MonitorInfo> = self
            .monitors
            .iter()
            .filter(|m| m.friendly_name.eq_ignore_ascii_case(q))
            .collect();
        if exact_name_matches.len() == 1 {
            return Ok(exact_name_matches[0]);
        }
        if exact_name_matches.len() > 1 {
            let matches = exact_name_matches
                .iter()
                .map(|m| m.display_label())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(QssError::AmbiguousMonitorSelector {
                query: selector.to_string(),
                matches,
            });
        }

        // 4. Substring match on friendly_name or short_id
        let partial_matches: Vec<&MonitorInfo> = self
            .monitors
            .iter()
            .filter(|m| {
                m.friendly_name.to_ascii_uppercase().contains(&q_upper)
                    || m.id.short_id().to_ascii_uppercase().contains(&q_upper)
            })
            .collect();

        match partial_matches.len() {
            0 => Err(QssError::MonitorNotFound(selector.to_string())),
            1 => Ok(partial_matches[0]),
            _ => {
                let matches = partial_matches
                    .iter()
                    .map(|m| m.display_label())
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(QssError::AmbiguousMonitorSelector {
                    query: selector.to_string(),
                    matches,
                })
            }
        }
    }
}
