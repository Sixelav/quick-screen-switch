use crate::error::{Result, VireventError};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Standard Windows DPI scale percentages supported by CCD source DPI scaling.
pub const STANDARD_DPI_SCALES: [u32; 12] =
    [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

impl Resolution {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn swapped(self) -> Self {
        Self {
            width: self.height,
            height: self.width,
        }
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Display rotation / orientation (`0°`, `90°`, `180°`, `270°`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayOrientation {
    #[default]
    Landscape,
    Portrait,
    LandscapeFlipped,
    PortraitFlipped,
}

impl DisplayOrientation {
    pub const ALL: [Self; 4] = [
        Self::Landscape,
        Self::Portrait,
        Self::LandscapeFlipped,
        Self::PortraitFlipped,
    ];

    pub const fn degrees(self) -> u16 {
        match self {
            Self::Landscape => 0,
            Self::Portrait => 90,
            Self::LandscapeFlipped => 180,
            Self::PortraitFlipped => 270,
        }
    }

    pub const fn from_degrees(deg: u16) -> Option<Self> {
        match deg {
            0 => Some(Self::Landscape),
            90 => Some(Self::Portrait),
            180 => Some(Self::LandscapeFlipped),
            270 => Some(Self::PortraitFlipped),
            _ => None,
        }
    }

    pub const fn is_portrait(self) -> bool {
        matches!(self, Self::Portrait | Self::PortraitFlipped)
    }

    /// Converts a canonical panel resolution (e.g. `2560x1440`) into the effective
    /// desktop bounding-box dimensions (`1440x2560` when rotated 90° or 270°).
    pub const fn apply_to_resolution(self, panel_res: Resolution) -> Resolution {
        if self.is_portrait() {
            panel_res.swapped()
        } else {
            panel_res
        }
    }
}

impl fmt::Display for DisplayOrientation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}°", self.degrees())
    }
}

impl FromStr for DisplayOrientation {
    type Err = VireventError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().trim_end_matches('°') {
            "0" | "landscape" => Ok(Self::Landscape),
            "90" | "portrait" => Ok(Self::Portrait),
            "180" | "landscape_flipped" | "landscapeflipped" => Ok(Self::LandscapeFlipped),
            "270" | "portrait_flipped" | "portraitflipped" => Ok(Self::PortraitFlipped),
            _ => Err(VireventError::InvalidFormat {
                field: "orientation",
                value: s.to_string(),
                expected: "0, 90, 180, 270 (or landscape / portrait / landscape_flipped / portrait_flipped)",
            }),
        }
    }
}

/// Optional display mode override parsed from `"WIDTHxHEIGHT"` or `"WIDTHxHEIGHT@HZ"` (e.g. `3840x2160` or `3840x2160@144`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeSpec {
    pub resolution: Resolution,
    pub refresh_hz: Option<u32>,
}

impl FromStr for ModeSpec {
    type Err = VireventError;

    fn from_str(s: &str) -> Result<Self> {
        let (res_part, hz_part) = match s.split_once('@') {
            Some((r, h)) => (r, Some(h.trim_end_matches("Hz").trim_end_matches("hz"))),
            None => (s, None),
        };

        let (w_str, h_str) = res_part
            .split_once('x')
            .or_else(|| res_part.split_once('X'))
            .ok_or_else(|| VireventError::InvalidFormat {
                field: "mode",
                value: s.to_string(),
                expected: "WIDTHxHEIGHT or WIDTHxHEIGHT@HZ (e.g. 3840x2160@144)",
            })?;

        let width: u32 = w_str.parse().map_err(|_| VireventError::InvalidFormat {
            field: "mode width",
            value: s.to_string(),
            expected: "positive integer width (e.g. 3840x2160)",
        })?;
        let height: u32 = h_str.parse().map_err(|_| VireventError::InvalidFormat {
            field: "mode height",
            value: s.to_string(),
            expected: "positive integer height (e.g. 3840x2160)",
        })?;

        if width == 0 || height == 0 {
            return Err(VireventError::InvalidFormat {
                field: "mode",
                value: s.to_string(),
                expected: "non-zero WIDTHxHEIGHT",
            });
        }

        let refresh_hz = match hz_part {
            Some(hz_s) => {
                let hz: u32 = hz_s.parse().map_err(|_| VireventError::InvalidFormat {
                    field: "refresh rate",
                    value: s.to_string(),
                    expected: "WIDTHxHEIGHT@HZ (e.g. 3840x2160@120)",
                })?;
                if hz == 0 {
                    return Err(VireventError::InvalidFormat {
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
    type Err = VireventError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "right" => Ok(Self::Right),
            "left" => Ok(Self::Left),
            "above" | "top" => Ok(Self::Above),
            "below" | "bottom" => Ok(Self::Below),
            other => {
                let (xs, ys) =
                    other
                        .split_once(',')
                        .ok_or_else(|| VireventError::InvalidFormat {
                            field: "position",
                            value: s.to_string(),
                            expected: "'right', 'left', 'above', 'below', or 'X,Y' (e.g. 2560,0)",
                        })?;
                let x: i32 = xs
                    .trim()
                    .parse()
                    .map_err(|_| VireventError::InvalidFormat {
                        field: "position X",
                        value: s.to_string(),
                        expected: "integer X,Y coordinates (e.g. 2560,0)",
                    })?;
                let y: i32 = ys
                    .trim()
                    .parse()
                    .map_err(|_| VireventError::InvalidFormat {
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AdapterTargetKey {
    pub adapter_low: u32,
    pub adapter_high: i32,
    pub target_id: u32,
}

fn default_scale_100() -> u32 {
    100
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub friendly_name: String,
    pub gdi_device_name: Option<String>,
    pub output_technology: String,
    pub is_active: bool,
    pub is_primary: bool,
    #[serde(default = "default_true")]
    pub is_connected: bool,
    pub position: Position,
    /// Canonical (unrotated) panel resolution.
    pub current_resolution: Option<Resolution>,
    pub preferred_resolution: Option<Resolution>,
    /// Desired or currently active vertical refresh rate in Hz.
    pub current_refresh_hz: Option<u32>,
    pub preferred_refresh_hz: Option<u32>,
    pub supported_modes: Vec<DisplayMode>,
    #[serde(default)]
    pub orientation: DisplayOrientation,
    #[serde(default)]
    pub hdr_supported: bool,
    #[serde(default)]
    pub hdr_enabled: bool,
    #[serde(default = "default_scale_100")]
    pub scale_percent: u32,
    #[serde(default = "default_scale_100")]
    pub recommended_scale_percent: u32,
    #[serde(default)]
    pub supported_scales: Vec<u32>,
    /// When duplicating another display, holds the master monitor's `short_id()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_of: Option<String>,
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

    /// Short connector tag suitable for compact UI badges (`DP`, `HDMI`, `USB-C`, `eDP`).
    pub fn short_connector(&self) -> &str {
        match self.output_technology.as_str() {
            "DisplayPort" => "DP",
            "USB-C DP" => "USB-C",
            other => other,
        }
    }

    /// Canonical unrotated resolution (`2560x1440`).
    pub fn effective_resolution(&self) -> Option<Resolution> {
        self.current_resolution.or(self.preferred_resolution)
    }

    /// Effective desktop dimensions accounting for `orientation` (`1440x2560` when rotated 90°/270°).
    pub fn desktop_resolution(&self) -> Option<Resolution> {
        self.effective_resolution()
            .map(|res| self.orientation.apply_to_resolution(res))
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

    /// Distinct supported canonical resolutions sorted from largest to smallest.
    pub fn unique_resolutions(&self) -> Vec<Resolution> {
        let mut list: Vec<Resolution> = Vec::new();
        for m in &self.supported_modes {
            let r = Resolution::new(m.width, m.height);
            if !list.contains(&r) {
                list.push(r);
            }
        }
        if let Some(pref) = self.preferred_resolution
            && !list.contains(&pref)
        {
            list.push(pref);
        }
        if let Some(curr) = self.current_resolution
            && !list.contains(&curr)
        {
            list.push(curr);
        }
        list.sort_by_key(|a| std::cmp::Reverse((a.width, a.height)));
        list
    }

    /// Distinct refresh rates supported at `res`, sorted descending (highest Hz first).
    pub fn refresh_rates_for(&self, res: Resolution) -> Vec<u32> {
        let mut rates: Vec<u32> = self
            .supported_modes
            .iter()
            .filter(|m| m.width == res.width && m.height == res.height)
            .map(|m| m.refresh_hz)
            .collect();
        if self.preferred_resolution == Some(res)
            && let Some(hz) = self.preferred_refresh_hz
            && !rates.contains(&hz)
        {
            rates.push(hz);
        }
        if self.current_resolution == Some(res)
            && let Some(hz) = self.current_refresh_hz
            && !rates.contains(&hz)
        {
            rates.push(hz);
        }
        if rates.is_empty() {
            rates.push(60);
        }
        rates.sort_unstable_by(|a, b| b.cmp(a));
        rates.dedup();
        rates
    }

    pub fn available_scales(&self) -> Vec<u32> {
        if self.supported_scales.is_empty() {
            vec![100, 125, 150, 175, 200, 225, 250]
        } else {
            self.supported_scales.clone()
        }
    }
}

impl fmt::Display for MonitorInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let gdi = self.gdi_device_name.as_deref().unwrap_or("detached");
        let status = if self.is_active { "Active" } else { "Disabled" };
        let primary = if self.is_primary { " [PRIMARY]" } else { "" };
        let hdr = if self.is_active && self.hdr_enabled {
            " [HDR]"
        } else if self.hdr_supported {
            " [HDR-ready]"
        } else {
            ""
        };
        let clone = self
            .clone_of
            .as_deref()
            .map(|src| format!(" [CLONE:{src}]"))
            .unwrap_or_default();
        let res = self
            .desktop_resolution()
            .map(|r| r.to_string())
            .unwrap_or_else(|| "?x?".to_string());
        let hz = self
            .effective_refresh_hz()
            .map(|h| format!(" @ {h}Hz"))
            .unwrap_or_default();
        let extra = if self.is_active {
            let rot = if self.orientation != DisplayOrientation::Landscape {
                format!(" {}", self.orientation)
            } else {
                String::new()
            };
            format!(" ({}%{rot}) pos {}", self.scale_percent, self.position)
        } else {
            String::new()
        };

        write!(
            f,
            "[{status}]{primary}{hdr}{clone} {} ({}, {gdi}) — {res}{hz}{extra}",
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

    pub fn primary_monitor(&self) -> Option<&MonitorInfo> {
        self.monitors.iter().find(|m| m.is_active && m.is_primary)
    }

    /// Resolves a user-supplied monitor selector against connected displays:
    /// 1. Exact EDID short ID (`SAM-75CB#0`, case-insensitive) or exact `device_path`
    /// 2. Exact GDI name (`\\.\DISPLAY1` or `DISPLAY1`, case-insensitive)
    /// 3. Exact friendly EDID name (`Philips UHDTV`, case-insensitive)
    /// 4. Unique case-insensitive substring match on friendly name or EDID short ID (`Philips`, `Odyssey`)
    pub fn resolve_monitor(&self, selector: &str) -> Result<&MonitorInfo> {
        let q = selector.trim();
        if q.is_empty() {
            return Err(VireventError::MonitorNotFound(selector.to_string()));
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
            return Err(VireventError::AmbiguousMonitorSelector {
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
            0 => Err(VireventError::MonitorNotFound(selector.to_string())),
            1 => Ok(partial_matches[0]),
            _ => {
                let matches = partial_matches
                    .iter()
                    .map(|m| m.display_label())
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(VireventError::AmbiguousMonitorSelector {
                    query: selector.to_string(),
                    matches,
                })
            }
        }
    }
}
